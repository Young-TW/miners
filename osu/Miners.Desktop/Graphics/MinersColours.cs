using osu.Framework.Extensions.Color4Extensions;
using osu.Framework.Graphics;
using osuTK.Graphics;

namespace Miners.Desktop.Graphics;

public static class MinersColours
{
    public static readonly Color4 Background = Color4Extensions.FromHex("17131f");
    public static readonly Color4 Surface = Color4Extensions.FromHex("282231");
    public static readonly Color4 SurfaceLight = Color4Extensions.FromHex("393140");
    public static readonly Color4 Pink = Color4Extensions.FromHex("ff66ab");
    public static readonly Color4 PinkDark = Color4Extensions.FromHex("c74d87");
    public static readonly Color4 Purple = Color4Extensions.FromHex("aa88ff");
    public static readonly Color4 Blue = Color4Extensions.FromHex("66ccff");
    public static readonly Color4 Green = Color4Extensions.FromHex("b3ff66");
    public static readonly Color4 Yellow = Color4Extensions.FromHex("ffdd55");
    public static readonly Color4 Red = Color4Extensions.FromHex("ff6666");
    public static readonly Color4 Text = Color4Extensions.FromHex("ffffff");
    public static readonly Color4 Muted = Color4Extensions.FromHex("b3a8bd");
    public static readonly Color4 DarkText = Color4Extensions.FromHex("241527");

    public static readonly Color4[] Teams =
    {
        Pink,
        Blue,
        Green,
        Yellow,
        Purple,
        Color4Extensions.FromHex("ff9966"),
        Color4Extensions.FromHex("66ffcc"),
        Color4Extensions.FromHex("cc88ff"),
    };

    public static Color4 ForTeam(ushort id) => id == 0 ? Muted : Teams[(id - 1) % Teams.Length];
    public static Color4 ForPlayer(ulong? id) => id is > 0 ? Teams[(int)((id.Value - 1) % (ulong)Teams.Length)] : Muted;

    public static FontUsage Font(float size = 20, bool bold = false) =>
        FrameworkFont.Regular.With(size: size, weight: bold ? "Bold" : "Regular");
}
