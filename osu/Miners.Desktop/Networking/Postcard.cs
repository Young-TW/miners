#nullable enable

using System;
using System.Buffers;
using System.Buffers.Binary;
using System.Collections.Generic;
using System.IO;
using System.Text;

namespace Miners.Desktop.Networking;

internal enum ClientMessageKind { Hello, SetTeam, AddTeam, MakeFfa, Start, Restart, Action, Resync, Ping }
internal enum ServerMessageKind { Welcome, State, Roster, Update, ActionAck, Pong, Error }

internal sealed record ConnectRequest(
    bool Create,
    string PlayerName,
    string Room,
    GameConfig? Config,
    ulong? Session);

internal sealed class ClientMessage
{
    public ClientMessageKind Kind { get; init; }
    public ConnectRequest? Connect { get; init; }
    public ulong Player { get; init; }
    public ushort Team { get; init; }
    public string? Text { get; init; }
    public GameConfig? Config { get; init; }
    public ulong RequestId { get; init; }
    public uint Index { get; init; }
    public bool Flag { get; init; }
    public ulong Nonce { get; init; }
}

internal sealed class ServerMessage
{
    public ServerMessageKind Kind { get; init; }
    public ulong Player { get; init; }
    public ulong Host { get; init; }
    public ulong Session { get; init; }
    public ulong Revision { get; init; }
    public ulong RequestId { get; init; }
    public ulong? ErrorRequestId { get; init; }
    public ulong Nonce { get; init; }
    public string Text { get; init; } = string.Empty;
    public RoomSnapshot? Snapshot { get; init; }
    public List<Player> Players { get; init; } = new();
    public List<Team> Teams { get; init; } = new();
    public MatchUpdate? Update { get; init; }
}

/// <summary>Minimal, strict postcard/serde v2 codec for the Miners protocol.</summary>
internal static class Postcard
{
    internal const int MaxFrameLength = 4 * 1024 * 1024;
    private const ushort ProtocolVersion = 2;
    private static readonly UTF8Encoding Utf8 = new(false, true);

    internal static byte[] Encode(ClientMessage message)
    {
        var w = new Writer();
        w.U32((uint)message.Kind);
        switch (message.Kind)
        {
            case ClientMessageKind.Hello:
                var connect = message.Connect ?? throw new InvalidDataException("missing connect request");
                w.U16(ProtocolVersion);
                if (connect.Create)
                {
                    w.U32(0);
                    w.String(connect.PlayerName);
                    WriteConfig(w, connect.Config ?? throw new InvalidDataException("missing game configuration"));
                }
                else
                {
                    w.U32(1);
                    w.String(connect.Room);
                    w.String(connect.PlayerName);
                    w.OptionU64(connect.Session);
                }
                break;
            case ClientMessageKind.SetTeam:
                w.U64(message.Player);
                w.U16(message.Team);
                break;
            case ClientMessageKind.AddTeam:
                w.String(message.Text ?? string.Empty);
                break;
            case ClientMessageKind.MakeFfa:
            case ClientMessageKind.Start:
            case ClientMessageKind.Resync:
                break;
            case ClientMessageKind.Restart:
                WriteConfig(w, message.Config ?? throw new InvalidDataException("missing game configuration"));
                break;
            case ClientMessageKind.Action:
                w.U64(message.RequestId);
                w.U32(message.Flag ? 1u : 0u);
                w.U32(message.Index);
                break;
            case ClientMessageKind.Ping:
                w.U64(message.Nonce);
                break;
            default:
                throw new InvalidDataException("unknown client message variant");
        }
        return w.ToArray();
    }

    internal static byte[] Frame(byte[] payload)
    {
        ValidatePayloadLength(payload.Length);
        var frame = new byte[payload.Length + 4];
        BinaryPrimitives.WriteUInt32LittleEndian(frame, (uint)payload.Length);
        payload.CopyTo(frame, 4);
        return frame;
    }

    internal static int ReadFrameLength(ReadOnlySpan<byte> header)
    {
        if (header.Length != 4)
            throw new ArgumentException("a frame header is four bytes", nameof(header));
        uint length = BinaryPrimitives.ReadUInt32LittleEndian(header);
        if (length > MaxFrameLength)
            throw new InvalidDataException($"frame has {length} bytes; the limit is {MaxFrameLength}");
        if (length == 0)
            throw new InvalidDataException("frames cannot be empty");
        return (int)length;
    }

    internal static ServerMessage Decode(ReadOnlySpan<byte> payload)
    {
        ValidatePayloadLength(payload.Length);
        var r = new Reader(payload);
        var result = r.U32() switch
        {
            0 => new ServerMessage { Kind = ServerMessageKind.Welcome, Player = r.U64(), Host = r.U64(), Session = r.U64(), Snapshot = ReadSnapshot(ref r) },
            1 => new ServerMessage { Kind = ServerMessageKind.State, Host = r.U64(), Snapshot = ReadSnapshot(ref r) },
            2 => new ServerMessage { Kind = ServerMessageKind.Roster, Revision = r.U64(), Host = r.U64(), Players = Vec(ref r, ReadPlayer), Teams = Vec(ref r, ReadTeam) },
            3 => new ServerMessage { Kind = ServerMessageKind.Update, Update = ReadUpdate(ref r) },
            4 => new ServerMessage { Kind = ServerMessageKind.ActionAck, RequestId = r.U64(), Revision = r.U64() },
            5 => new ServerMessage { Kind = ServerMessageKind.Pong, Nonce = r.U64() },
            6 => new ServerMessage { Kind = ServerMessageKind.Error, ErrorRequestId = r.OptionU64(), Text = r.String() },
            _ => throw new InvalidDataException("unknown server message variant"),
        };
        r.End();
        return result;
    }

    private static void ValidatePayloadLength(int length)
    {
        if ((uint)length > MaxFrameLength)
            throw new InvalidDataException($"frame has {length} bytes; the limit is {MaxFrameLength}");
        if (length == 0)
            throw new InvalidDataException("frames cannot be empty");
    }

    private static void WriteConfig(Writer w, GameConfig config)
    {
        w.U16(config.Width);
        w.U16(config.Height);
        w.U32(config.Mines);
        w.U64(config.Seed);
        w.U32((uint)config.Mode);
        w.Bool(config.NoGuess);
    }

    private static GameConfig ReadConfig(ref Reader r) => new()
    {
        Width = r.U16(), Height = r.U16(), Mines = r.U32(), Seed = r.U64(),
        Mode = (GameMode)r.Variant(1), NoGuess = r.Bool(),
    };

    private static CellView ReadCell(ref Reader r) => new()
    {
        Index = r.U32(), State = (CellState)r.Variant(2), Adjacent = r.Byte(),
        Mine = r.Bool(), Player = r.OptionU64(),
    };

    private static Player ReadPlayer(ref Reader r) => new()
    {
        Id = r.U64(), Name = r.String(), Team = r.U16(), Connected = r.Bool(),
    };

    private static TeamStats ReadStats(ref Reader r) => new()
    {
        SafeRevealed = r.U32(), MinesHit = r.U32(), CorrectFlags = r.U32(), WrongFlags = r.U32(),
    };

    private static Team ReadTeam(ref Reader r) => new()
    {
        Id = r.U16(), Name = r.String(), Score = r.I32(), Stats = ReadStats(ref r),
    };

    private static TeamScore ReadTeamScore(ref Reader r) => new()
    {
        Id = r.U16(), Score = r.I32(), Stats = ReadStats(ref r),
    };

    private static RaceTeam ReadRaceTeam(ref Reader r) => new()
    {
        Id = r.U16(), Status = (RaceStatus)r.Variant(2), RemainingSafe = r.U32(),
    };

    private static ushort ReadU16(ref Reader r) => r.U16();

    private static RoomSnapshot ReadSnapshot(ref Reader r) => new()
    {
        Room = r.String(), Revision = r.U64(), Phase = (GamePhase)r.Variant(2), Config = ReadConfig(ref r),
        Players = Vec(ref r, ReadPlayer), Teams = Vec(ref r, ReadTeam), Cells = Vec(ref r, ReadCell),
        RemainingSafe = r.U32(), Winners = Vec(ref r, ReadU16), RaceTeams = Vec(ref r, ReadRaceTeam),
        Ranking = Vec(ref r, ReadU16),
    };

    private static MatchUpdate ReadUpdate(ref Reader r) => new()
    {
        Revision = r.U64(), Cells = Vec(ref r, ReadCell), RemainingSafe = r.U32(),
        Teams = Vec(ref r, ReadTeamScore), Phase = (GamePhase)r.Variant(2), Winners = Vec(ref r, ReadU16),
        BoardTeam = r.OptionU16(), RaceTeams = Vec(ref r, ReadRaceTeam), Ranking = Vec(ref r, ReadU16),
    };

    private delegate T ItemReader<T>(ref Reader reader);

    private static List<T> Vec<T>(ref Reader r, ItemReader<T> read)
    {
        int count = r.Count();
        var values = new List<T>(Math.Min(count, 1024));
        for (int i = 0; i < count; i++)
            values.Add(read(ref r));
        return values;
    }

    private sealed class Writer
    {
        private readonly ArrayBufferWriter<byte> bytes = new(256);
        internal byte[] ToArray() => bytes.WrittenSpan.ToArray();

        internal void Byte(byte value)
        {
            bytes.GetSpan(1)[0] = value;
            bytes.Advance(1);
        }

        internal void Bool(bool value) => Byte(value ? (byte)1 : (byte)0);
        internal void U16(ushort value) => U64(value);
        internal void U32(uint value) => U64(value);

        internal void U64(ulong value)
        {
            do
            {
                byte b = (byte)(value & 0x7f);
                value >>= 7;
                if (value != 0) b |= 0x80;
                Byte(b);
            } while (value != 0);
        }

        internal void I32(int value) => U32(((uint)value << 1) ^ (uint)(value >> 31));

        internal void OptionU64(ulong? value)
        {
            Bool(value.HasValue);
            if (value.HasValue) U64(value.Value);
        }

        internal void String(string value)
        {
            int length = Utf8.GetByteCount(value);
            U64((ulong)length);
            var destination = bytes.GetSpan(length);
            Utf8.GetBytes(value.AsSpan(), destination);
            bytes.Advance(length);
        }
    }

    private ref struct Reader
    {
        private readonly ReadOnlySpan<byte> bytes;
        private int position;
        internal Reader(ReadOnlySpan<byte> bytes) { this.bytes = bytes; position = 0; }
        private int Remaining => bytes.Length - position;

        internal byte Byte()
        {
            if (Remaining == 0) throw new InvalidDataException("unexpected end of postcard data");
            return bytes[position++];
        }

        internal bool Bool() => Byte() switch
        {
            0 => false,
            1 => true,
            _ => throw new InvalidDataException("invalid postcard boolean"),
        };

        internal ulong U64()
        {
            ulong value = 0;
            for (int i = 0; i < 10; i++)
            {
                byte b = Byte();
                if (i == 9 && (b & 0xfe) != 0)
                    throw new InvalidDataException("postcard varint overflows u64");
                value |= (ulong)(b & 0x7f) << (7 * i);
                if ((b & 0x80) == 0)
                {
                    if (i != 0 && b == 0)
                        throw new InvalidDataException("non-canonical postcard varint");
                    return value;
                }
            }
            throw new InvalidDataException("postcard varint overflows u64");
        }

        internal ushort U16()
        {
            ulong value = U64();
            if (value > ushort.MaxValue) throw new InvalidDataException("postcard varint overflows u16");
            return (ushort)value;
        }

        internal uint U32()
        {
            ulong value = U64();
            if (value > uint.MaxValue) throw new InvalidDataException("postcard varint overflows u32");
            return (uint)value;
        }

        internal uint Variant(uint maximum)
        {
            uint value = U32();
            if (value > maximum) throw new InvalidDataException("unknown postcard enum variant");
            return value;
        }

        internal int I32()
        {
            uint value = U32();
            return (int)(value >> 1) ^ -(int)(value & 1);
        }

        internal ulong? OptionU64() => Bool() ? U64() : null;
        internal ushort? OptionU16() => Bool() ? U16() : null;

        internal string String()
        {
            int length = Count();
            var value = Utf8.GetString(bytes.Slice(position, length));
            position += length;
            return value;
        }

        internal int Count()
        {
            ulong count = U64();
            if (count > int.MaxValue || count > (ulong)Remaining)
                throw new InvalidDataException("postcard length exceeds remaining data");
            return (int)count;
        }

        internal void End()
        {
            if (Remaining != 0)
                throw new InvalidDataException($"message has {Remaining} trailing bytes");
        }
    }
}
