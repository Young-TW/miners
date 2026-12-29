using osu.Framework.Allocation;
using osu.Framework.Extensions.Color4Extensions;
using osu.Framework.Graphics;
using osu.Framework.Graphics.Containers;
using osu.Framework.Graphics.Shapes;
using osu.Framework.Graphics.Sprites;
using osu.Framework.Graphics.UserInterface;
using osu.Framework.Input.Events;
using osuTK;
using osuTK.Graphics;

namespace Miners.Desktop.Graphics;

public partial class LazerPanel : Container
{
    public LazerPanel(Color4? colour = null, float radius = 14)
    {
        Masking = true;
        CornerRadius = radius;
        AddInternal(new Box
        {
            RelativeSizeAxes = Axes.Both,
            Colour = colour ?? MinersColours.Surface,
            Depth = float.MaxValue,
        });
    }
}

public partial class LazerButton : BasicButton
{
    [Resolved]
    private ButtonAudio audio { get; set; } = null!;

    public LazerButton(string text = "", Color4? colour = null)
    {
        Size = new Vector2(190, 52);
        Masking = true;
        CornerRadius = 9;
        Text = text;
        BackgroundColour = colour ?? MinersColours.SurfaceLight;
        FlashColour = Color4.White.Opacity(0.35f);
        HoverColour = Color4.White.Opacity(0.15f);
        DisabledColour = Color4.Gray.Opacity(0.7f);
    }

    protected override bool OnHover(HoverEvent e)
    {
        if (Enabled.Value)
            audio.PlayHover();
        return base.OnHover(e);
    }

    protected override bool OnClick(ClickEvent e)
    {
        if (Enabled.Value)
            audio.PlayClick();
        return base.OnClick(e);
    }

    protected override SpriteText CreateText() => new()
    {
        Anchor = Anchor.Centre,
        Origin = Anchor.Centre,
        Font = MinersColours.Font(19, true),
        Colour = MinersColours.Text,
        Depth = -1,
    };
}

public partial class LazerTextBox : BasicTextBox
{
    public LazerTextBox(string placeholder = "")
    {
        Height = 48;
        RelativeSizeAxes = Axes.X;
        CornerRadius = 8;
        Masking = true;
        PlaceholderText = placeholder;
        FontSize = 20;
        BackgroundFocused = MinersColours.Purple.Opacity(0.25f);
        BackgroundUnfocused = MinersColours.Background.Opacity(0.9f);
        BackgroundCommit = MinersColours.PinkDark;
        ReleaseFocusOnCommit = true;
    }

    protected override Color4 SelectionColour => MinersColours.Pink;

    protected override SpriteText CreatePlaceholder() => new FadingPlaceholderText
    {
        Colour = MinersColours.Muted.Opacity(0.65f),
        Font = MinersColours.Font(18),
        Anchor = Anchor.CentreLeft,
        Origin = Anchor.CentreLeft,
        X = CaretWidth,
    };
}

public partial class MenuButton : ClickableContainer
{
    [Resolved]
    private ButtonAudio audio { get; set; } = null!;

    private readonly Box hover;
    private float restingX;

    protected override void LoadComplete()
    {
        base.LoadComplete();
        restingX = X;
    }

    public MenuButton(string title, string subtitle, Color4 colour, string key)
    {
        Size = new Vector2(510, 94);
        Shear = new Vector2(-0.18f, 0);
        Masking = true;
        CornerRadius = 6;

        InternalChildren = new Drawable[]
        {
            new Box { RelativeSizeAxes = Axes.Both, Colour = colour },
            hover = new Box
            {
                RelativeSizeAxes = Axes.Both,
                Colour = Color4.White,
                Alpha = 0,
                Blending = BlendingParameters.Additive,
            },
            new SpriteText
            {
                Text = title,
                Font = MinersColours.Font(36, true),
                Position = new Vector2(42, 10),
            },
            new SpriteText
            {
                Text = subtitle,
                Font = MinersColours.Font(16),
                Colour = MinersColours.DarkText.Opacity(0.75f),
                Position = new Vector2(44, 59),
            },
            new SpriteText
            {
                Text = key,
                Font = MinersColours.Font(25, true),
                Anchor = Anchor.CentreRight,
                Origin = Anchor.CentreRight,
                X = -60,
                Colour = MinersColours.DarkText.Opacity(0.6f),
            },
        };
    }

    protected override bool OnHover(HoverEvent e)
    {
        if (Enabled.Value)
            audio.PlayHover();
        hover.FadeTo(0.12f, 180);
        this.MoveToX(restingX + 18, 280, Easing.OutQuint);
        return base.OnHover(e);
    }

    protected override void OnHoverLost(HoverLostEvent e)
    {
        hover.FadeOut(180);
        this.MoveToX(restingX, 350, Easing.OutQuint);
        base.OnHoverLost(e);
    }

    protected override bool OnClick(ClickEvent e)
    {
        if (Enabled.Value)
            audio.PlayMenuClick();
        this.ScaleTo(0.985f).ScaleTo(1, 240, Easing.OutQuint);
        return base.OnClick(e);
    }
}

public partial class Dot : CircularContainer
{
    public Dot(Color4 colour, float size = 10)
    {
        Size = new Vector2(size);
        Masking = true;
        Child = new Box { RelativeSizeAxes = Axes.Both, Colour = colour };
    }
}

public static class Text
{
    public static SpriteText Create(string text, float size = 20, bool bold = false, Color4? colour = null) => new()
    {
        Text = text,
        Font = MinersColours.Font(size, bold),
        Colour = colour ?? MinersColours.Text,
    };
}
