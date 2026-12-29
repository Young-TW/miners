using Miners.Desktop.Graphics;
using Miners.Desktop.Networking;
using Miners.Desktop.Screens;
using osu.Framework.Allocation;
using osu.Framework.Graphics;
using osu.Framework.Graphics.Containers;
using osu.Framework.Graphics.Shapes;
using osu.Framework.Graphics.Sprites;
using osuTK;

namespace Miners.Desktop;

public partial class MinersGame : osu.Framework.Game
{
    private readonly MinersClient client = new();
    private readonly Container content = new() { RelativeSizeAxes = Axes.Both };
    private readonly SpriteText status = Text.Create("offline", 16, colour: MinersColours.Muted);
    private readonly Dot statusDot = new(MinersColours.Muted, 9);
    private MinersScreen? current;
    private DependencyContainer dependencies = null!;

    protected override IReadOnlyDependencyContainer CreateChildDependencies(IReadOnlyDependencyContainer parent) =>
        dependencies = new DependencyContainer(base.CreateChildDependencies(parent));

    [BackgroundDependencyLoader]
    private void load()
    {
        dependencies.CacheAs(client);
        dependencies.CacheAs(this);

        Child = new DrawSizePreservingFillContainer
        {
            TargetDrawSize = new Vector2(1366, 768),
            Strategy = DrawSizePreservationStrategy.Minimum,
            Child = new Container
            {
                RelativeSizeAxes = Axes.Both,
                Children = new Drawable[]
                {
                    new MinersBackground(),
                    content,
                    new Container
                    {
                        RelativeSizeAxes = Axes.X,
                        Height = 54,
                        Depth = -100,
                        Children = new Drawable[]
                        {
                            new Box
                            {
                                RelativeSizeAxes = Axes.Both,
                                Colour = MinersColours.Background,
                                Alpha = 0.94f,
                            },
                            Text.Create("miners", 26, true).With(text =>
                            {
                                text.Position = new Vector2(30, 9);
                                text.Colour = MinersColours.Pink;
                            }),
                            Text.Create("MULTIPLAYER MINESWEEPER", 12, true, MinersColours.Muted).With(text =>
                                text.Position = new Vector2(132, 21)),
                            new FillFlowContainer
                            {
                                AutoSizeAxes = Axes.Both,
                                Direction = FillDirection.Horizontal,
                                Spacing = new Vector2(9, 0),
                                Anchor = Anchor.CentreRight,
                                Origin = Anchor.CentreRight,
                                X = -28,
                                Children = new Drawable[] { statusDot, status },
                            },
                        },
                    },
                    new Container
                    {
                        RelativeSizeAxes = Axes.X,
                        Height = 30,
                        Anchor = Anchor.BottomLeft,
                        Origin = Anchor.BottomLeft,
                        Depth = -100,
                        Children = new Drawable[]
                        {
                            new Box { RelativeSizeAxes = Axes.Both, Colour = MinersColours.Background },
                            Text.Create("server-authoritative  /  protocol v2  /  osu!framework", 12, colour: MinersColours.Muted)
                                .With(text => text.Position = new Vector2(28, 7)),
                        },
                    },
                },
            },
        };

        content.Padding = new MarginPadding { Top = 54, Bottom = 30 };
    }

    protected override void LoadComplete()
    {
        base.LoadComplete();

        // Game creates AudioManager in its own base loader, after derived loaders.
        dependencies.CacheAs(new ButtonAudio(Audio));
        Show(new MainScreen());
    }

    protected override void Update()
    {
        client.Poll();

        if (client.IsOnline && client.Snapshot is { } snapshot)
        {
            bool lobby = snapshot.Phase == GamePhase.Lobby;
            if ((lobby && current is not LobbyScreen) || (!lobby && current is not MatchScreen))
                Show(lobby ? new LobbyScreen() : new MatchScreen());
        }
        else if (!client.IsConnecting && current is LobbyScreen or MatchScreen)
        {
            Show(new MainScreen());
        }

        status.Text = client.IsOnline ? $"online  /  {client.Snapshot?.Room ?? "connected"}" :
            client.IsConnecting ? "connecting..." : "offline";
        status.Colour = client.IsOnline ? MinersColours.Green : MinersColours.Muted;
        statusDot.Colour = status.Colour;

        base.Update();
    }

    public void ShowConnection(bool join = false)
    {
        if (current is not ConnectionScreen)
            Show(new ConnectionScreen(join));
    }

    public void ShowHelp() => Show(new HelpScreen());

    public void ReturnHome()
    {
        client.Disconnect();
        Show(new MainScreen());
    }

    public void BackFromConnection()
    {
        if (!client.IsOnline)
            client.Disconnect();
        Show(new MainScreen());
    }

    private void Show(MinersScreen next)
    {
        var previous = current;
        current = next;

        next.Anchor = Anchor.Centre;
        next.Origin = Anchor.Centre;
        next.Alpha = 0;
        next.Scale = new Vector2(1.015f);
        content.Add(next);
        next.FadeIn(220, Easing.OutQuint).ScaleTo(1, 320, Easing.OutQuint);

        if (previous != null)
        {
            previous.FadeOut(160, Easing.OutQuint)
                .ScaleTo(0.985f, 180, Easing.OutQuint)
                .Finally(screen => screen.Expire());
        }
    }

    protected override void Dispose(bool isDisposing)
    {
        client.Dispose();
        base.Dispose(isDisposing);
    }
}
