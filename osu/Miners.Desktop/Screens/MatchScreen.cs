using Miners.Desktop.Graphics;
using Miners.Desktop.Networking;
using osu.Framework.Graphics;
using osu.Framework.Graphics.Containers;
using osuTK;

namespace Miners.Desktop.Screens;

public partial class MatchScreen : MinersScreen
{
    private readonly SpriteText heading = Text.Create("minefield.", 42, true);
    private readonly SpriteText round = Text.Create("", 16, true, MinersColours.Pink);
    private readonly SpriteText remaining = Text.Create("", 22, true);
    private readonly SpriteText network = Text.Create("", 13, colour: MinersColours.Muted);
    private readonly SpriteText status = Text.Create("", 14, colour: MinersColours.Muted);
    private readonly FillFlowContainer scores = new()
    {
        RelativeSizeAxes = Axes.X,
        AutoSizeAxes = Axes.Y,
        Direction = FillDirection.Vertical,
        Spacing = new Vector2(0, 10),
    };
    private readonly LazerButton flagButton = new("flag mode / off") { Size = new Vector2(290, 46) };
    private readonly LazerButton restart = new("new round", MinersColours.Pink) { Size = new Vector2(290, 46) };
    private BoardView board = null!;
    private bool flagMode;
    private int lastVersion = -1;

    protected override void LoadComplete()
    {
        base.LoadComplete();
        board = new BoardView(Client.CanInteract, () => flagMode, Client.IsPending, Client.Reveal, Client.Flag)
        {
            Position = new Vector2(40, 128),
            Size = new Vector2(950, 516),
        };
        flagButton.Action = () =>
        {
            flagMode = !flagMode;
            flagButton.Text = flagMode ? "flag mode / on" : "flag mode / off";
            flagButton.BackgroundColour = flagMode ? MinersColours.PinkDark : MinersColours.SurfaceLight;
            lastVersion = -1;
        };
        restart.Action = restartRound;

        InternalChildren = new Drawable[]
        {
            heading.With(text => text.Position = new Vector2(66, 24)),
            round.With(text => text.Position = new Vector2(66, 83)),
            remaining.With(text =>
            {
                text.Anchor = Anchor.TopRight;
                text.Origin = Anchor.TopRight;
                text.Position = new Vector2(-390, 45);
            }),
            board,
            new LazerPanel
            {
                Position = new Vector2(1012, 84),
                Size = new Vector2(314, 560),
                Children = new Drawable[]
                {
                    Text.Create("LIVE STANDINGS", 14, true, MinersColours.Pink)
                        .With(text => text.Position = new Vector2(18, 17)),
                    new BasicScrollContainer
                    {
                        Position = new Vector2(18, 52),
                        Size = new Vector2(278, 353),
                        Child = scores,
                    },
                    flagButton.With(button => button.Position = new Vector2(12, 421)),
                    restart.With(button => button.Position = new Vector2(12, 478)),
                    network.With(text => text.Position = new Vector2(18, 533)),
                },
            },
            status.With(text => text.Position = new Vector2(66, 654)),
            new LazerButton("leave", MinersColours.SurfaceLight)
            {
                Size = new Vector2(155, 42),
                Position = new Vector2(1160, 22),
                Action = Game.ReturnHome,
            },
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

        heading.Text = snapshot.Phase == GamePhase.Finished ? "round complete." : "minefield.";
        round.Text = $"ROOM {snapshot.Room}  /  {(snapshot.Config.Mode == GameMode.Shared ? "SHARED BOARD" : "TEAM RACE")}  /  REV {snapshot.Revision}";
        round.Colour = snapshot.Phase == GamePhase.Finished ? MinersColours.Green : MinersColours.Pink;
        remaining.Text = $"{snapshot.RemainingSafe} safe cells left";
        status.Text = Client.Status;
        network.Text = $"ping {formatTime(Client.PingMilliseconds)}  /  action {formatTime(Client.ActionMilliseconds)}";
        restart.Alpha = snapshot.Phase == GamePhase.Finished && Client.IsHost ? 1 : 0;

        board.UpdateBoard(snapshot);
        scores.Clear();

        IEnumerable<Team> ordered = snapshot.Config.Mode == GameMode.Race
            ? snapshot.Teams.OrderBy(team =>
            {
                int index = snapshot.Ranking.IndexOf(team.Id);
                return index < 0 ? int.MaxValue : index;
            })
            : snapshot.Teams.OrderByDescending(team => team.Score).ThenBy(team => team.Id);

        int place = 0;
        foreach (var team in ordered)
        {
            place++;
            var race = snapshot.RaceTeams.FirstOrDefault(entry => entry.Id == team.Id);
            bool winner = snapshot.Winners.Contains(team.Id);
            string state = race == null ? $"{team.Stats.SafeRevealed} revealed" :
                $"{race.Status.ToString().ToLowerInvariant()}  /  {race.RemainingSafe} left";
            scores.Add(new LazerPanel(winner ? MinersColours.Yellow.Opacity(0.22f) : MinersColours.SurfaceLight, 9)
            {
                RelativeSizeAxes = Axes.X,
                Height = 93,
                Children = new Drawable[]
                {
                    Text.Create($"{place:00}", 25, true, MinersColours.ForTeam(team.Id).Opacity(0.65f))
                        .With(text => text.Position = new Vector2(12, 13)),
                    Text.Create($"{(winner ? "* " : "")}{team.Name}", 18, true, MinersColours.ForTeam(team.Id))
                        .With(text =>
                        {
                            text.Position = new Vector2(55, 12);
                            text.MaxWidth = 130;
                            text.Truncate = true;
                        }),
                    Text.Create(team.Score.ToString("+#;-#;0"), 26, true).With(text =>
                    {
                        text.Anchor = Anchor.TopRight;
                        text.Origin = Anchor.TopRight;
                        text.Position = new Vector2(-13, 8);
                    }),
                    Text.Create(state, 13, colour: MinersColours.Muted)
                        .With(text => text.Position = new Vector2(55, 44)),
                    Text.Create($"{team.Stats.MinesHit} mines  /  {team.Stats.CorrectFlags} correct  /  {team.Stats.WrongFlags} wrong", 12, colour: MinersColours.Muted)
                        .With(text => text.Position = new Vector2(55, 66)),
                },
            });
        }
    }

    private void restartRound()
    {
        if (Client.Snapshot is not { } snapshot)
            return;
        Client.Restart(new GameConfig
        {
            Width = snapshot.Config.Width,
            Height = snapshot.Config.Height,
            Mines = snapshot.Config.Mines,
            Seed = (ulong)DateTimeOffset.UtcNow.Ticks,
            Mode = snapshot.Config.Mode,
            NoGuess = snapshot.Config.NoGuess,
        });
    }

    private static string formatTime(double? milliseconds) => milliseconds.HasValue ? $"{milliseconds.Value:0} ms" : "--";
}
