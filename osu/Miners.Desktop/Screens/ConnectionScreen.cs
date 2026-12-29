using Miners.Desktop.Graphics;
using Miners.Desktop.Networking;
using osu.Framework.Graphics;
using osu.Framework.Graphics.Containers;
using osuTK;

namespace Miners.Desktop.Screens;

public partial class ConnectionScreen : MinersScreen
{
    private readonly bool joining;
    private readonly LazerTextBox server = new("127.0.0.1:7000") { Text = "127.0.0.1:7000" };
    private readonly LazerTextBox player = new("1-24 characters") { Text = "Player", LengthLimit = 24 };
    private readonly LazerTextBox room = new("six-character code") { LengthLimit = 6 };
    private readonly LazerTextBox width = new("20") { Text = "20", LengthLimit = 3 };
    private readonly LazerTextBox height = new("16") { Text = "16", LengthLimit = 3 };
    private readonly LazerTextBox mines = new("50") { Text = "50", LengthLimit = 4 };
    private readonly LazerButton create;
    private readonly LazerButton join;
    private readonly LazerButton mode;
    private readonly LazerButton noGuess;
    private readonly SpriteText status = Text.Create("Ready when you are.", 16, colour: MinersColours.Muted);
    private GameMode selectedMode;
    private bool selectedNoGuess;
    private int lastVersion = -1;

    public ConnectionScreen(bool joining)
    {
        this.joining = joining;
        create = new LazerButton("create room", MinersColours.Pink) { Size = new Vector2(225, 56) };
        join = new LazerButton("join room", MinersColours.Purple) { Size = new Vector2(200, 56) };
        mode = new LazerButton { Size = new Vector2(486, 48) };
        noGuess = new LazerButton { Size = new Vector2(486, 48) };
    }

    protected override void LoadComplete()
    {
        base.LoadComplete();

        create.Action = createRoom;
        join.Action = joinRoom;
        mode.Action = () =>
        {
            selectedMode = selectedMode == GameMode.Shared ? GameMode.Race : GameMode.Shared;
            updateChoices();
        };
        noGuess.Action = () =>
        {
            selectedNoGuess = !selectedNoGuess;
            updateChoices();
        };

        InternalChildren = new Drawable[]
        {
            Text.Create(joining ? "join the match." : "set up your game.", 46, true)
                .With(text => text.Position = new Vector2(90, 32)),
            Text.Create("No account needed. Just a server, a name and a clear path.", 19, colour: MinersColours.Muted)
                .With(text => text.Position = new Vector2(94, 100)),
            new LazerPanel
            {
                Position = new Vector2(90, 178),
                Size = new Vector2(600, 390),
                Children = new Drawable[]
                {
                    new InputField("SERVER", server) { Position = new Vector2(30, 25), Width = 540 },
                    new InputField("PLAYER NAME", player) { Position = new Vector2(30, 127), Width = 540 },
                    new InputField("ROOM CODE  /  ONLY WHEN JOINING", room) { Position = new Vector2(30, 229), Width = 540 },
                    status.With(text => text.Position = new Vector2(30, 330)),
                },
            },
            new LazerPanel
            {
                Position = new Vector2(730, 178),
                Size = new Vector2(546, 390),
                Children = new Drawable[]
                {
                    Text.Create("NEW ROOM SETTINGS", 14, true, MinersColours.Pink)
                        .With(text => text.Position = new Vector2(30, 20)),
                    new InputField("WIDTH", width) { Position = new Vector2(30, 57), Width = 224 },
                    new InputField("HEIGHT", height) { Position = new Vector2(292, 57), Width = 224 },
                    new InputField("MINES", mines) { Position = new Vector2(30, 157), Width = 224 },
                    Text.Create("2-100 each side\n10,000 cells maximum", 15, colour: MinersColours.Muted)
                        .With(text => text.Position = new Vector2(294, 184)),
                    mode.With(button => button.Position = new Vector2(30, 256)),
                    noGuess.With(button => button.Position = new Vector2(30, 315)),
                },
            },
            create.With(button => button.Position = new Vector2(90, 599)),
            join.With(button => button.Position = new Vector2(333, 599)),
            new LazerButton("reconnect", MinersColours.SurfaceLight)
            {
                Position = new Vector2(551, 599),
                Size = new Vector2(180, 56),
                Action = () => Client.Reconnect(server.Text.Trim()),
            },
            new LazerButton("back", MinersColours.SurfaceLight)
            {
                Position = new Vector2(1086, 599),
                Size = new Vector2(190, 56),
                Action = Game.BackFromConnection,
            },
        };

        create.BackgroundColour = joining ? MinersColours.SurfaceLight : MinersColours.Pink;
        join.BackgroundColour = joining ? MinersColours.Purple : MinersColours.SurfaceLight;
        updateChoices();
        GetContainingFocusManager()?.ChangeFocus(joining ? room : player);
    }

    protected override void Update()
    {
        base.Update();
        if (lastVersion == Client.Version)
            return;

        lastVersion = Client.Version;
        status.Text = Client.Status;
        status.Colour = Client.IsConnecting ? MinersColours.Blue : MinersColours.Muted;
        create.Enabled.Value = !Client.IsConnecting;
        join.Enabled.Value = !Client.IsConnecting;
    }

    private void updateChoices()
    {
        mode.Text = selectedMode == GameMode.Shared
            ? "SHARED BOARD  /  score attack"
            : "TEAM RACE  /  identical mines";
        mode.BackgroundColour = selectedMode == GameMode.Shared ? MinersColours.PinkDark : MinersColours.Purple;
        noGuess.Text = selectedNoGuess ? "NO-GUESS  /  ON" : "NO-GUESS  /  OFF";
        noGuess.BackgroundColour = selectedNoGuess ? MinersColours.Blue : MinersColours.SurfaceLight;
    }

    private GameConfig? readConfig()
    {
        if (!ushort.TryParse(width.Text, out ushort w) || !ushort.TryParse(height.Text, out ushort h) ||
            !uint.TryParse(mines.Text, out uint m) || w < 2 || h < 2 || w > 100 || h > 100 ||
            w * h > 10_000 || m == 0 || m >= (uint)w * h)
        {
            status.Text = "Use 2-100 per side, at most 10,000 cells, and 1 to cell-count-1 mines.";
            status.Colour = MinersColours.Red;
            return null;
        }

        return new GameConfig
        {
            Width = w,
            Height = h,
            Mines = m,
            Seed = (ulong)DateTimeOffset.UtcNow.Ticks,
            Mode = selectedMode,
            NoGuess = selectedNoGuess,
        };
    }

    private void createRoom()
    {
        var config = readConfig();
        if (config == null || player.Text.Trim().Length == 0)
        {
            if (config != null)
                status.Text = "Enter a player name.";
            return;
        }

        Client.ConnectCreate(server.Text.Trim(), player.Text.Trim(), config);
    }

    private void joinRoom()
    {
        if (player.Text.Trim().Length == 0 || room.Text.Trim().Length != 6)
        {
            status.Text = "Enter a player name and a six-character room code.";
            status.Colour = MinersColours.Red;
            return;
        }

        Client.ConnectJoin(server.Text.Trim(), room.Text.Trim().ToUpperInvariant(), player.Text.Trim());
    }

    private partial class InputField : Container
    {
        public InputField(string label, Drawable input)
        {
            AutoSizeAxes = Axes.Y;
            Children = new Drawable[]
            {
                Text.Create(label, 13, true, MinersColours.Muted),
                input.With(field => field.Y = 25),
            };
        }
    }
}
