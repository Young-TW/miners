using Miners.Desktop.Graphics;
using Miners.Desktop.Networking;
using osu.Framework.Graphics;
using osu.Framework.Graphics.Containers;
using osuTK;

namespace Miners.Desktop.Screens;

public partial class LobbyScreen : MinersScreen
{
    private readonly SpriteText roomCode = Text.Create("------", 36, true, MinersColours.Pink);
    private readonly SpriteText details = Text.Create("", 17, colour: MinersColours.Muted);
    private readonly SpriteText hostHint = Text.Create("", 15, colour: MinersColours.Muted);
    private readonly SpriteText status = Text.Create("", 15, colour: MinersColours.Muted);
    private readonly FillFlowContainer players = rosterFlow();
    private readonly FillFlowContainer teams = rosterFlow();
    private readonly LazerTextBox teamName = new("new team name") { LengthLimit = 24 };
    private readonly Container hostArea = new() { RelativeSizeAxes = Axes.X, Height = 110 };
    private readonly LazerButton start = new("start round", MinersColours.Pink) { Size = new Vector2(230, 56) };
    private int lastVersion = -1;

    protected override void LoadComplete()
    {
        base.LoadComplete();
        start.Action = Client.Start;
        InternalChildren = new Drawable[]
        {
            Text.Create("multiplayer lobby.", 46, true)
                .With(text => text.Position = new Vector2(90, 26)),
            roomCode.With(text => text.Position = new Vector2(90, 99)),
            new LazerPanel(MinersColours.SurfaceLight, 6)
            {
                Position = new Vector2(68, 100),
                Size = new Vector2(8, 46),
            },
            details.With(text => text.Position = new Vector2(285, 120)),
            new LazerPanel
            {
                Position = new Vector2(90, 188),
                Size = new Vector2(600, 395),
                Children = new Drawable[]
                {
                    Text.Create("PLAYERS", 14, true, MinersColours.Pink)
                        .With(text => text.Position = new Vector2(28, 20)),
                    Text.Create("Choose a team with the button on your row.", 15, colour: MinersColours.Muted)
                        .With(text => text.Position = new Vector2(28, 49)),
                    new BasicScrollContainer
                    {
                        Position = new Vector2(28, 88),
                        Size = new Vector2(544, 275),
                        ScrollbarVisible = true,
                        Child = players,
                    },
                },
            },
            new LazerPanel
            {
                Position = new Vector2(730, 188),
                Size = new Vector2(546, 395),
                Children = new Drawable[]
                {
                    hostArea.With(area =>
                    {
                        area.Position = new Vector2(30, 23);
                        area.Children = new Drawable[]
                        {
                            new Container
                            {
                                Size = new Vector2(310, 48),
                                Children = new Drawable[] { teamName },
                            },
                            new LazerButton("add team", MinersColours.Purple)
                            {
                                Position = new Vector2(326, 0),
                                Size = new Vector2(160, 48),
                                Action = addTeam,
                            },
                            new LazerButton("one player per team / FFA", MinersColours.SurfaceLight)
                            {
                                Position = new Vector2(0, 60),
                                Size = new Vector2(486, 38),
                                Action = Client.MakeFfa,
                            },
                        };
                    }),
                    hostHint.With(text => text.Position = new Vector2(30, 35)),
                    new BasicScrollContainer
                    {
                        Position = new Vector2(30, 145),
                        Size = new Vector2(486, 220),
                        Child = teams,
                    },
                },
            },
            start.With(button => button.Position = new Vector2(90, 609)),
            new LazerButton("leave room", MinersColours.SurfaceLight)
            {
                Position = new Vector2(1046, 609),
                Size = new Vector2(230, 56),
                Action = Game.ReturnHome,
            },
            status.With(text =>
            {
                text.Position = new Vector2(348, 628);
                text.MaxWidth = 660;
                text.Truncate = true;
            }),
        };
        refresh();
    }

    protected override void Update()
    {
        base.Update();
        if (lastVersion == Client.Version)
            return;
        lastVersion = Client.Version;
        refresh();
    }

    private void refresh()
    {
        if (Client.Snapshot is not { } snapshot)
            return;

        roomCode.Text = snapshot.Room;
        roomCode.Colour = MinersColours.Pink;
        status.Text = $"{Client.Status}  /  FFA, n vs n, 2v2v3 or any custom team size";
        details.Text = $"{snapshot.Config.Width} x {snapshot.Config.Height}  /  {snapshot.Config.Mines} mines  /  " +
                       $"{(snapshot.Config.Mode == GameMode.Shared ? "shared board" : "team race")}" +
                       $"{(snapshot.Config.NoGuess ? "  /  no-guess" : "")}";
        start.Enabled.Value = Client.IsHost && snapshot.Players.Count > 0;
        hostArea.Alpha = Client.IsHost ? 1 : 0;
        hostHint.Alpha = Client.IsHost ? 0 : 1;
        hostHint.Text = "The host manages teams and starts the match. Pick your team below.";

        players.Clear();
        foreach (var player in snapshot.Players.OrderBy(player => player.Id))
        {
            var team = snapshot.Teams.FirstOrDefault(team => team.Id == player.Team);
            var nextTeam = nextTeamId(snapshot, player.Team);
            var canChange = Client.IsHost || player.Id == Client.PlayerId;
            players.Add(new LazerPanel(MinersColours.SurfaceLight, 8)
            {
                RelativeSizeAxes = Axes.X,
                Height = 60,
                Children = new Drawable[]
                {
                    new Dot(player.Connected ? MinersColours.Green : MinersColours.Muted, 9)
                        { Position = new Vector2(17, 25) },
                    Text.Create($"{player.Name}{(player.Id == Client.PlayerId ? " / you" : "")}" +
                                $"{(player.Id == Client.HostId ? " / host" : "")}", 18, true)
                        .With(text =>
                        {
                            text.Position = new Vector2(40, 17);
                            text.MaxWidth = 310;
                            text.Truncate = true;
                        }),
                    new LazerButton(team?.Name ?? "unassigned", MinersColours.ForTeam(player.Team).Opacity(0.65f))
                    {
                        Size = new Vector2(170, 40),
                        Anchor = Anchor.TopRight,
                        Origin = Anchor.TopRight,
                        Position = new Vector2(-12, 10),
                        Enabled = { Value = canChange },
                        Action = () => Client.SetTeam(player.Id, nextTeam),
                    },
                },
            });
        }

        teams.Clear();
        foreach (var team in snapshot.Teams.OrderBy(team => team.Id))
        {
            ushort teamId = team.Id;
            int count = snapshot.Players.Count(player => player.Team == teamId);
            bool mine = snapshot.Players.FirstOrDefault(player => player.Id == Client.PlayerId)?.Team == teamId;
            teams.Add(new LazerPanel(MinersColours.ForTeam(teamId).Opacity(0.18f), 8)
            {
                RelativeSizeAxes = Axes.X,
                Height = 67,
                Margin = new MarginPadding { Bottom = 8 },
                Children = new Drawable[]
                {
                    Text.Create(team.Name, 20, true, MinersColours.ForTeam(teamId))
                        .With(text =>
                        {
                            text.Position = new Vector2(16, 8);
                            text.MaxWidth = 280;
                            text.Truncate = true;
                        }),
                    Text.Create($"{count} player{(count == 1 ? "" : "s")}  /  score {team.Score:+#;-#;0}", 14, colour: MinersColours.Muted)
                        .With(text => text.Position = new Vector2(16, 39)),
                    new LazerButton(mine ? "your team" : "join", mine ? MinersColours.PinkDark : MinersColours.SurfaceLight)
                    {
                        Size = new Vector2(115, 39),
                        Anchor = Anchor.TopRight,
                        Origin = Anchor.TopRight,
                        Position = new Vector2(-12, 14),
                        Enabled = { Value = !mine },
                        Action = () => Client.SetTeam(Client.PlayerId, teamId),
                    },
                },
            });
        }
    }

    private static ushort nextTeamId(RoomSnapshot snapshot, ushort current)
    {
        if (snapshot.Teams.Count == 0)
            return current;
        int index = snapshot.Teams.FindIndex(team => team.Id == current);
        return snapshot.Teams[(index + 1 + snapshot.Teams.Count) % snapshot.Teams.Count].Id;
    }

    private void addTeam()
    {
        if (!string.IsNullOrWhiteSpace(teamName.Text))
        {
            Client.AddTeam(teamName.Text.Trim());
            teamName.Text = string.Empty;
        }
    }

    private static FillFlowContainer rosterFlow() => new()
    {
        RelativeSizeAxes = Axes.X,
        AutoSizeAxes = Axes.Y,
        Direction = FillDirection.Vertical,
        Spacing = new Vector2(0, 8),
    };
}
