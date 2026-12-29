#nullable enable

using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Net.Sockets;
using System.Threading;
using System.Threading.Channels;
using System.Threading.Tasks;

namespace Miners.Desktop.Networking;

/// <summary>
/// UI-thread owner for a Miners connection. Call <see cref="Poll"/> regularly; socket work stays
/// on background tasks and all state mutations happen in the public methods on the caller thread.
/// </summary>
public sealed class MinersClient : IDisposable
{
    private const int MaxPendingActions = 64;
    private static readonly TimeSpan ConnectTimeout = TimeSpan.FromSeconds(8);
    private static readonly long TimerInterval = Stopwatch.Frequency * 2;

    private readonly Dictionary<ulong, PendingAction> pending = new();
    private readonly Dictionary<ulong, long> pings = new();
    private Connection? connection;
    private ConnectRequest? reconnectRequest;
    private string playerName = string.Empty;
    private ulong nextRequest = 1;
    private long? lastPing;
    private long? awaitingSnapshot;
    private bool disposed;

    public RoomSnapshot? Snapshot { get; private set; }
    public ulong PlayerId { get; private set; }
    public ulong HostId { get; private set; }
    public ulong SessionId { get; private set; }
    public bool IsOnline { get; private set; }
    public bool IsConnecting { get; private set; }
    public bool IsHost => IsOnline && PlayerId != 0 && PlayerId == HostId;
    public string Status { get; private set; } = "Not connected";
    public double? PingMilliseconds { get; private set; }
    public double? ActionMilliseconds { get; private set; }
    public int Version { get; private set; }

    public void ConnectCreate(string address, string name, GameConfig config)
    {
        ArgumentNullException.ThrowIfNull(name);
        ArgumentNullException.ThrowIfNull(config);
        var request = new ConnectRequest(true, name, string.Empty, Copy(config), null);
        reconnectRequest = request;
        playerName = name;
        StartConnection(address, request);
    }

    public void ConnectJoin(string address, string room, string name, ulong? session = null)
    {
        ArgumentNullException.ThrowIfNull(room);
        ArgumentNullException.ThrowIfNull(name);
        var request = new ConnectRequest(false, name, room, null, session);
        reconnectRequest = request;
        playerName = name;
        StartConnection(address, request);
    }

    public void Reconnect(string address)
    {
        ThrowIfDisposed();
        if (reconnectRequest is not { } request)
        {
            SetStatus("No previous room is available to reconnect to.");
            return;
        }
        StartConnection(address, request);
    }

    public void SetTeam(ulong player, ushort team) =>
        Send(new ClientMessage { Kind = ClientMessageKind.SetTeam, Player = player, Team = team });

    public void AddTeam(string name) =>
        Send(new ClientMessage { Kind = ClientMessageKind.AddTeam, Text = name });

    public void MakeFfa() => Send(new ClientMessage { Kind = ClientMessageKind.MakeFfa });
    public void Start() => Send(new ClientMessage { Kind = ClientMessageKind.Start });

    public void Restart(GameConfig config)
    {
        ArgumentNullException.ThrowIfNull(config);
        Send(new ClientMessage { Kind = ClientMessageKind.Restart, Config = Copy(config) });
    }

    public void Reveal(uint index) => BeginAction(index, false);
    public void Flag(uint index) => BeginAction(index, true);
    public void Resync() => RequestSnapshot(Timestamp());

    public bool IsPending(uint index)
    {
        foreach (var action in pending.Values)
            if (action.Index == index) return true;
        return false;
    }

    public bool CanInteract()
    {
        if (!IsOnline || Snapshot is not { Phase: GamePhase.Playing } snapshot)
            return false;
        ushort? localTeam = null;
        foreach (var player in snapshot.Players)
            if (player.Id == PlayerId) { localTeam = player.Team; break; }
        foreach (var team in snapshot.RaceTeams)
            if (team.Id == localTeam && team.Status != RaceStatus.Racing) return false;
        return true;
    }

    /// <summary>Drains pending network events and advances ping and snapshot timers without waiting.</summary>
    public void Poll()
    {
        if (disposed) return;
        var current = connection;
        if (current is not null)
        {
            while (current.Events.Reader.TryRead(out var networkEvent))
            {
                if (networkEvent.Message is { } message)
                {
                    ApplyMessage(message, Timestamp());
                    continue;
                }
                if (ReferenceEquals(current, connection))
                {
                    MarkDisconnected(networkEvent.Error ?? "Connection closed");
                    StopConnection();
                }
                break;
            }
        }

        long now = Timestamp();
        if (awaitingSnapshot is long snapshotStarted && now - snapshotStarted >= TimerInterval)
        {
            awaitingSnapshot = null;
            SetStatus("Snapshot request timed out; retrying");
            RequestSnapshot(now);
        }
        if (IsOnline && (lastPing is not long pingStarted || now - pingStarted >= TimerInterval))
        {
            lastPing = now;
            ulong nonce = AllocateRequest();
            pings[nonce] = now;
            Send(new ClientMessage { Kind = ClientMessageKind.Ping, Nonce = nonce });
        }
    }

    public void Disconnect(bool forget = true)
    {
        if (disposed) return;
        StopConnection();
        IsOnline = false;
        IsConnecting = false;
        awaitingSnapshot = null;
        lastPing = null;
        pending.Clear();
        pings.Clear();
        if (forget)
        {
            reconnectRequest = null;
            playerName = string.Empty;
            Snapshot = null;
            PlayerId = HostId = SessionId = 0;
            PingMilliseconds = ActionMilliseconds = null;
        }
        Status = forget ? "Not connected" : "Disconnected";
        Touch();
    }

    public void Dispose()
    {
        if (disposed) return;
        Disconnect();
        disposed = true;
    }

    private void StartConnection(string address, ConnectRequest request)
    {
        ThrowIfDisposed();
        ArgumentNullException.ThrowIfNull(address);
        StopConnection();
        Snapshot = null;
        PlayerId = HostId = SessionId = 0;
        IsOnline = false;
        IsConnecting = true;
        PingMilliseconds = ActionMilliseconds = null;
        pending.Clear();
        pings.Clear();
        awaitingSnapshot = null;
        lastPing = null;
        nextRequest = 1;
        address = address.Trim();
        Status = $"Connecting to {address}…";
        var created = new Connection();
        connection = created;
        Touch();
        _ = Task.Run(() => RunConnection(created, address, request));
    }

    private static async Task RunConnection(Connection connection, string address, ConnectRequest request)
    {
        var token = connection.Cancellation.Token;
        try
        {
            var (host, port) = ParseAddress(address);
            await connection.Socket.ConnectAsync(host, port, token).AsTask()
                .WaitAsync(ConnectTimeout, token).ConfigureAwait(false);
            connection.Socket.NoDelay = true;
            var stream = connection.Socket.GetStream();
            await WriteMessage(stream, new ClientMessage
            {
                Kind = ClientMessageKind.Hello,
                Connect = request,
            }, token).ConfigureAwait(false);
            var first = await ReadMessage(stream, token).ConfigureAwait(false);
            if (first.Kind == ServerMessageKind.Error)
                throw new InvalidDataException(first.Text);
            if (first.Kind != ServerMessageKind.Welcome)
                throw new InvalidDataException("server did not send a Welcome message");
            if (!await Emit(connection, new NetworkEvent(first, null), token).ConfigureAwait(false))
                return;
            await Pump(connection, stream, token).ConfigureAwait(false);
        }
        catch (Exception error)
        {
            if (!token.IsCancellationRequested)
                await Emit(connection, new NetworkEvent(null, Describe(error)), token).ConfigureAwait(false);
        }
        finally
        {
            connection.Outgoing.Writer.TryComplete();
            connection.Events.Writer.TryComplete();
            connection.Socket.Dispose();
        }
    }

    private static async Task Pump(Connection connection, NetworkStream stream, CancellationToken token)
    {
        using var ioCancellation = CancellationTokenSource.CreateLinkedTokenSource(token);
        var reader = ReadMessages(connection, stream, ioCancellation.Token);
        try
        {
            while (true)
            {
                var writable = connection.Outgoing.Reader.WaitToReadAsync(ioCancellation.Token).AsTask();
                var completed = await Task.WhenAny(reader, writable).ConfigureAwait(false);
                if (completed == reader)
                {
                    await reader.ConfigureAwait(false);
                    throw new EndOfStreamException();
                }
                if (!await writable.ConfigureAwait(false))
                    throw new IOException("connection is closed");
                while (connection.Outgoing.Reader.TryRead(out var message))
                    await WriteMessage(stream, message, ioCancellation.Token).ConfigureAwait(false);
            }
        }
        finally
        {
            try { ioCancellation.Cancel(); } catch (ObjectDisposedException) { }
            try { connection.Socket.Close(); } catch (ObjectDisposedException) { }
            try { await reader.ConfigureAwait(false); } catch { /* Observe socket/cancellation errors. */ }
        }
    }

    private static async Task ReadMessages(Connection connection, NetworkStream stream, CancellationToken token)
    {
        while (!token.IsCancellationRequested)
        {
            var message = await ReadMessage(stream, token).ConfigureAwait(false);
            if (!await Emit(connection, new NetworkEvent(message, null), token).ConfigureAwait(false))
                return;
        }
    }

    private static async Task<bool> Emit(Connection connection, NetworkEvent networkEvent, CancellationToken token)
    {
        try
        {
            await connection.Events.Writer.WriteAsync(networkEvent, token).ConfigureAwait(false);
            return true;
        }
        catch (Exception error) when (error is OperationCanceledException or ChannelClosedException or ObjectDisposedException)
        {
            return false;
        }
    }

    private static async Task<ServerMessage> ReadMessage(NetworkStream stream, CancellationToken token)
    {
        var header = new byte[4];
        await stream.ReadExactlyAsync(header, token).ConfigureAwait(false);
        int length = Postcard.ReadFrameLength(header);
        var payload = new byte[length];
        await stream.ReadExactlyAsync(payload, token).ConfigureAwait(false);
        return Postcard.Decode(payload);
    }

    private static async Task WriteMessage(NetworkStream stream, ClientMessage message, CancellationToken token)
    {
        var frame = Postcard.Frame(Postcard.Encode(message));
        await stream.WriteAsync(frame, token).ConfigureAwait(false);
        await stream.FlushAsync(token).ConfigureAwait(false);
    }

    private void ApplyMessage(ServerMessage message, long now)
    {
        switch (message.Kind)
        {
            case ServerMessageKind.Welcome:
                var welcome = message.Snapshot!;
                PlayerId = message.Player;
                HostId = message.Host;
                SessionId = message.Session;
                IsOnline = true;
                IsConnecting = false;
                Status = $"Connected to {welcome.Room}";
                reconnectRequest = new ConnectRequest(false, playerName, welcome.Room, null, message.Session);
                lastPing = null;
                ReplaceSnapshot(welcome);
                break;
            case ServerMessageKind.State:
                HostId = message.Host;
                ReplaceSnapshot(message.Snapshot!);
                Status = "State synchronized";
                break;
            case ServerMessageKind.Roster:
                HostId = message.Host;
                if (ShouldApply(message.Revision, now) && Snapshot is { } roster)
                {
                    roster.Players = message.Players;
                    roster.Teams = message.Teams;
                    roster.Revision = message.Revision;
                }
                break;
            case ServerMessageKind.Update:
                ApplyUpdate(message.Update!, now);
                break;
            case ServerMessageKind.ActionAck:
                if (pending.Remove(message.RequestId, out var action))
                    ActionMilliseconds = ElapsedMilliseconds(action.Started, now);
                break;
            case ServerMessageKind.Pong:
                if (pings.Remove(message.Nonce, out long started))
                    PingMilliseconds = ElapsedMilliseconds(started, now);
                break;
            case ServerMessageKind.Error:
                if (message.ErrorRequestId is ulong requestId) pending.Remove(requestId);
                Status = message.Text;
                break;
        }
        Touch();
    }

    private void ApplyUpdate(MatchUpdate update, long now)
    {
        if (!ShouldApply(update.Revision, now) || Snapshot is not { } snapshot) return;
        foreach (var cell in update.Cells)
        {
            if (cell.Index >= snapshot.Cells.Count)
            {
                Status = "Server sent an invalid cell index; requesting a snapshot";
                RequestSnapshot(now);
                return;
            }
        }
        foreach (var cell in update.Cells)
            snapshot.Cells[(int)cell.Index] = cell;
        foreach (var score in update.Teams)
            foreach (var team in snapshot.Teams)
                if (team.Id == score.Id)
                {
                    team.Score = score.Score;
                    team.Stats = score.Stats;
                    break;
                }
        snapshot.RemainingSafe = update.RemainingSafe;
        snapshot.Phase = update.Phase;
        snapshot.Winners = update.Winners;
        snapshot.RaceTeams = update.RaceTeams;
        snapshot.Ranking = update.Ranking;
        snapshot.Revision = update.Revision;
    }

    private bool ShouldApply(ulong revision, long now)
    {
        if (Snapshot is not { } snapshot) return false;
        if (awaitingSnapshot.HasValue || revision <= snapshot.Revision) return false;
        if (revision != unchecked(snapshot.Revision + 1))
        {
            Status = $"Revision gap ({snapshot.Revision} -> {revision}); requesting a full snapshot";
            RequestSnapshot(now);
            return false;
        }
        return true;
    }

    private void ReplaceSnapshot(RoomSnapshot snapshot)
    {
        awaitingSnapshot = null;
        pending.Clear();
        Snapshot = snapshot;
    }

    private void BeginAction(uint index, bool flag)
    {
        ThrowIfDisposed();
        if (!IsOnline) { SetStatus("Not connected"); return; }
        if (pending.Count >= MaxPendingActions)
        {
            SetStatus("Too many unacknowledged actions; waiting for the server");
            return;
        }
        foreach (var action in pending.Values)
            if (action.Index == index) return;
        ulong id = AllocateRequest();
        pending[id] = new PendingAction(index, Timestamp());
        Touch();
        Send(new ClientMessage { Kind = ClientMessageKind.Action, RequestId = id, Index = index, Flag = flag });
    }

    private void RequestSnapshot(long now)
    {
        ThrowIfDisposed();
        if (awaitingSnapshot.HasValue) return;
        awaitingSnapshot = now;
        Send(new ClientMessage { Kind = ClientMessageKind.Resync });
    }

    private void Send(ClientMessage message)
    {
        ThrowIfDisposed();
        string? error = null;
        if (connection is not { } current) error = "Not connected";
        else if (!current.Outgoing.Writer.TryWrite(message)) error = "outgoing action queue is full";
        if (error is null) return;
        if (message.Kind == ClientMessageKind.Action) pending.Remove(message.RequestId);
        if (message.Kind == ClientMessageKind.Resync) awaitingSnapshot = null;
        if (message.Kind == ClientMessageKind.Ping) pings.Remove(message.Nonce);
        SetStatus(error);
    }

    private ulong AllocateRequest()
    {
        ulong id = nextRequest;
        nextRequest = unchecked(nextRequest + 1);
        if (nextRequest == 0) nextRequest = 1;
        return id;
    }

    private void MarkDisconnected(string message)
    {
        IsOnline = false;
        IsConnecting = false;
        awaitingSnapshot = null;
        lastPing = null;
        pending.Clear();
        pings.Clear();
        Status = message;
        Touch();
    }

    private void StopConnection()
    {
        var old = connection;
        connection = null;
        old?.Stop();
    }

    private void SetStatus(string status)
    {
        if (Status == status) return;
        Status = status;
        Touch();
    }

    private void Touch() => Version = unchecked(Version + 1);
    private void ThrowIfDisposed() => ObjectDisposedException.ThrowIf(disposed, this);
    private static long Timestamp() => Stopwatch.GetTimestamp();
    private static double ElapsedMilliseconds(long started, long now) =>
        (now - started) * 1000.0 / Stopwatch.Frequency;

    private static GameConfig Copy(GameConfig source) => new()
    {
        Width = source.Width, Height = source.Height, Mines = source.Mines, Seed = source.Seed,
        Mode = source.Mode, NoGuess = source.NoGuess,
    };

    private static (string Host, int Port) ParseAddress(string address)
    {
        string host, portText;
        if (address.StartsWith('['))
        {
            int end = address.IndexOf(']');
            if (end <= 1 || end + 1 >= address.Length || address[end + 1] != ':')
                throw new InvalidDataException("address must have the form [IPv6]:port");
            host = address.Substring(1, end - 1);
            portText = address.Substring(end + 2);
        }
        else
        {
            int colon = address.LastIndexOf(':');
            if (colon <= 0 || colon != address.IndexOf(':'))
                throw new InvalidDataException("address must have the form host:port; bracket IPv6 addresses");
            host = address.Substring(0, colon);
            portText = address.Substring(colon + 1);
        }
        if (!int.TryParse(portText, NumberStyles.None, CultureInfo.InvariantCulture, out int port) ||
            port is < 1 or > 65535)
            throw new InvalidDataException("address port must be between 1 and 65535");
        return (host, port);
    }

    private static string Describe(Exception error) => error switch
    {
        EndOfStreamException => "server closed the connection",
        TimeoutException => "Connection timed out",
        OperationCanceledException => "Connection canceled",
        _ => string.IsNullOrWhiteSpace(error.Message) ? error.GetType().Name : error.Message,
    };

    private readonly record struct PendingAction(uint Index, long Started);
    private readonly record struct NetworkEvent(ServerMessage? Message, string? Error);

    private sealed class Connection
    {
        internal readonly TcpClient Socket = new();
        internal readonly CancellationTokenSource Cancellation = new();
        internal readonly Channel<ClientMessage> Outgoing = Channel.CreateBounded<ClientMessage>(
            new BoundedChannelOptions(256) { SingleReader = true, SingleWriter = false, FullMode = BoundedChannelFullMode.Wait });
        internal readonly Channel<NetworkEvent> Events = Channel.CreateBounded<NetworkEvent>(
            new BoundedChannelOptions(1024) { SingleReader = true, SingleWriter = false, FullMode = BoundedChannelFullMode.Wait });
        private int stopped;

        internal void Stop()
        {
            if (Interlocked.Exchange(ref stopped, 1) != 0) return;
            Cancellation.Cancel();
            Outgoing.Writer.TryComplete();
            Events.Writer.TryComplete();
            try { Socket.Close(); } catch (ObjectDisposedException) { }
        }
    }
}
