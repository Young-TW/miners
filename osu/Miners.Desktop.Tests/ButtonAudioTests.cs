using System.Buffers.Binary;
using System.Text;
using Miners.Desktop.Graphics;
using Xunit;

namespace Miners.Desktop.Tests;

public sealed class ButtonAudioTests
{
    [Theory]
    [InlineData("button-hover")]
    [InlineData("button-click")]
    [InlineData("menu-click")]
    public void EmbedsAValidShortPcmWave(string name)
    {
        using var stream = typeof(ButtonAudio).Assembly.GetManifestResourceStream($"Miners.Resources.Audio.{name}.wav");
        Assert.NotNull(stream);

        Span<byte> header = stackalloc byte[44];
        stream.ReadExactly(header);

        Assert.Equal("RIFF", Encoding.ASCII.GetString(header[..4]));
        Assert.Equal("WAVE", Encoding.ASCII.GetString(header[8..12]));
        Assert.Equal("fmt ", Encoding.ASCII.GetString(header[12..16]));
        Assert.Equal(1, BinaryPrimitives.ReadUInt16LittleEndian(header[20..22])); // PCM
        Assert.Equal(1, BinaryPrimitives.ReadUInt16LittleEndian(header[22..24])); // mono
        Assert.Equal(44_100u, BinaryPrimitives.ReadUInt32LittleEndian(header[24..28]));
        Assert.Equal(16, BinaryPrimitives.ReadUInt16LittleEndian(header[34..36]));
        Assert.Equal("data", Encoding.ASCII.GetString(header[36..40]));

        uint dataLength = BinaryPrimitives.ReadUInt32LittleEndian(header[40..44]);
        Assert.Equal(stream.Length, 44 + dataLength);
        Assert.InRange(dataLength, 1_000u, 17_640u); // non-empty and at most 200 ms

        var pcm = new byte[dataLength];
        stream.ReadExactly(pcm);
        Assert.Contains(pcm, value => value != 0);
    }
}
