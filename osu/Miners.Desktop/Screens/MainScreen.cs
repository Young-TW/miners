using Miners.Desktop.Graphics;
using osu.Framework.Allocation;
using osu.Framework.Graphics;
using osu.Framework.Graphics.Containers;
using osu.Framework.Graphics.Shapes;
using osu.Framework.Graphics.Sprites;
using osu.Framework.Input.Events;
using osuTK;
using osuTK.Input;

namespace Miners.Desktop.Screens;

public partial class MainScreen : MinersScreen
{
    protected override void LoadComplete()
    {
        base.LoadComplete();

        InternalChildren = new Drawable[]
        {
            new MinersLogo
            {
                Position = new Vector2(145, 165),
                Action = () => Game.ShowConnection(),
            },
            new Container
            {
                Position = new Vector2(680, 155),
                AutoSizeAxes = Axes.Both,
                Children = new Drawable[]
                {
                    Text.Create("clear the field.", 48, true).With(text => text.Position = new Vector2(10, 0)),
                    Text.Create("outthink the other teams.", 24, colour: MinersColours.Muted)
                        .With(text => text.Position = new Vector2(12, 63)),
                    new MenuButton("play", "create a room and start a match", MinersColours.Pink, "1")
                    {
                        Position = new Vector2(0, 132),
                        Action = () => Game.ShowConnection(),
                    },
                    new MenuButton("join", "jump in with a six-character room code", MinersColours.Purple, "2")
                    {
                        Position = new Vector2(0, 240),
                        Action = () => Game.ShowConnection(true),
                    },
                    new MenuButton("how to play", "learn the mines, flags and scoring", MinersColours.Blue, "?")
                    {
                        Position = new Vector2(0, 348),
                        Action = Game.ShowHelp,
                    },
                },
            },
            Text.Create("ONE BOARD. EVERY REVEAL COUNTS.", 13, true, MinersColours.Muted)
                .With(text => text.Position = new Vector2(182, 574)),
        };
    }

    protected override bool OnKeyDown(KeyDownEvent e)
    {
        switch (e.Key)
        {
            case Key.Number1:
            case Key.Enter:
                Sounds.PlayMenuClick();
                Game.ShowConnection();
                return true;
            case Key.Number2:
                Sounds.PlayMenuClick();
                Game.ShowConnection(true);
                return true;
            case Key.Slash:
                Sounds.PlayMenuClick();
                Game.ShowHelp();
                return true;
            default:
                return base.OnKeyDown(e);
        }
    }
}

public partial class MinersLogo : ClickableContainer
{
    [Resolved]
    private ButtonAudio audio { get; set; } = null!;

    private Box flash = null!;

    public MinersLogo()
    {
        Size = new Vector2(350);
        Masking = true;
        CornerRadius = 175;
    }

    protected override void LoadComplete()
    {
        base.LoadComplete();
        InternalChildren = new Drawable[]
        {
            new Box { RelativeSizeAxes = Axes.Both, Colour = MinersColours.Pink },
            new Circle
            {
                Size = new Vector2(330),
                Anchor = Anchor.Centre,
                Origin = Anchor.Centre,
                Colour = MinersColours.PinkDark,
                Alpha = 0.35f,
            },
            new Container
            {
                AutoSizeAxes = Axes.Both,
                Anchor = Anchor.Centre,
                Origin = Anchor.Centre,
                Children = new Drawable[]
                {
                    new Triangle
                    {
                        Size = new Vector2(43, 39),
                        Position = new Vector2(133, -12),
                        Colour = MinersColours.DarkText.Opacity(0.2f),
                        Rotation = 20,
                    },
                    Text.Create("miners!", 65, true).With(text =>
                    {
                        text.Anchor = Anchor.Centre;
                        text.Origin = Anchor.Centre;
                        text.Y = -8;
                        text.Colour = MinersColours.DarkText;
                    }),
                    Text.Create("FIND THE CLEAR PATH", 12, true).With(text =>
                    {
                        text.Anchor = Anchor.Centre;
                        text.Origin = Anchor.Centre;
                        text.Y = 55;
                        text.Colour = MinersColours.DarkText.Opacity(0.75f);
                    }),
                },
            },
            flash = new Box
            {
                RelativeSizeAxes = Axes.Both,
                Colour = osuTK.Graphics.Color4.White,
                Alpha = 0,
                Blending = BlendingParameters.Additive,
            },
        };

        this.ScaleTo(1.025f, 1900, Easing.InOutSine).Then().ScaleTo(1, 1900, Easing.InOutSine).Loop();
    }

    protected override bool OnHover(HoverEvent e)
    {
        if (Enabled.Value)
            audio.PlayHover();
        flash.FadeTo(0.09f, 200);
        return base.OnHover(e);
    }

    protected override void OnHoverLost(HoverLostEvent e)
    {
        flash.FadeOut(200);
        base.OnHoverLost(e);
    }

    protected override bool OnClick(ClickEvent e)
    {
        if (Enabled.Value)
            audio.PlayMenuClick();
        return base.OnClick(e);
    }
}
