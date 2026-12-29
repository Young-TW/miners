using Miners.Desktop.Networking;
using Xunit;

namespace Miners.Desktop.Tests;

public sealed class PostcardTests
{
    [Fact]
    public void FlagActionMatchesTheRustProtocolFixture()
    {
        // crates/protocol/examples/size.rs uses request_id 129 and Flag { index: 250 }.
        byte[] frame = Postcard.Frame(Postcard.Encode(new ClientMessage
        {
            Kind = ClientMessageKind.Action,
            RequestId = 129,
            Flag = true,
            Index = 250,
        }));

        Assert.Equal(new byte[] { 6, 0, 0, 0, 6, 0x81, 1, 1, 0xfa, 1 }, frame);
        Assert.True(frame.Length < 16);
    }

    [Fact]
    public void CreateHelloUsesUtf8AndTheDeclaredConfigOrder()
    {
        byte[] payload = Postcard.Encode(new ClientMessage
        {
            Kind = ClientMessageKind.Hello,
            Connect = new ConnectRequest(true, "玩家", string.Empty, new GameConfig
            {
                Width = 8,
                Height = 8,
                Mines = 8,
                Seed = 21,
                Mode = GameMode.Race,
                NoGuess = true,
            }, null),
        });

        Assert.Equal(new byte[]
        {
            0, 2, 0, // Hello, protocol v2, Create
            6, 0xe7, 0x8e, 0xa9, 0xe5, 0xae, 0xb6, // UTF-8 玩家
            8, 8, 8, 21, 1, 1, // width, height, mines, seed, Race, no-guess
        }, payload);
    }

    [Fact]
    public void PingUsesAnUnsignedLeb128Nonce()
    {
        byte[] payload = Postcard.Encode(new ClientMessage
        {
            Kind = ClientMessageKind.Ping,
            Nonce = ulong.MaxValue,
        });

        Assert.Equal(new byte[] { 8, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 1 }, payload);
    }

    [Fact]
    public void ReadsPongAndOptionalErrorRequest()
    {
        var pong = Postcard.Decode(new byte[] { 5, 0xac, 2 });
        Assert.Equal(300ul, pong.Nonce);

        var error = Postcard.Decode(new byte[]
        {
            6, 1, 0x81, 1, 4, (byte)'d', (byte)'o', (byte)'n', (byte)'e',
        });
        Assert.Equal(129ul, error.ErrorRequestId);
        Assert.Equal("done", error.Text);
    }

    [Fact]
    public void ReadsNegativeTeamScoresAsSignedZigzag()
    {
        var roster = Postcard.Decode(new byte[]
        {
            2, // Roster
            1, 1, // revision, host
            0, // empty players
            1, 1, 1, (byte)'R', 9, 0, 0, 0, 0, // one team, score -5, empty stats
        });

        Assert.Single(roster.Teams);
        Assert.Equal(-5, roster.Teams[0].Score);
    }

    [Fact]
    public void RejectsEmptyOversizedAndTrailingFrames()
    {
        Assert.Throws<InvalidDataException>(() => Postcard.ReadFrameLength(new byte[4]));
        Assert.Throws<InvalidDataException>(() => Postcard.ReadFrameLength(new byte[] { 1, 0, 0, 65 }));
        Assert.Throws<InvalidDataException>(() => Postcard.Decode(new byte[] { 5, 42, 0 }));
    }
}
