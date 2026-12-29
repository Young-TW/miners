using Miners.Desktop.Graphics;
using Miners.Desktop.Networking;
using osu.Framework.Graphics;
using osu.Framework.Graphics.Containers;
using osu.Framework.Graphics.Shapes;
using osu.Framework.Input.Events;
using osuTK;
using osuTK.Graphics;
using osuTK.Input;

namespace Miners.Desktop.Screens;

public partial class BoardView : CompositeDrawable
{
    private const float tile_size = 40;
    private const float tile_step = 42;
    private readonly Container grid = new() { Anchor = Anchor.Centre, Origin = Anchor.Centre };
    private readonly Func<bool> canInteract;
    private readonly Func<bool> flagMode;
    private readonly Func<uint, bool> isPending;
    private readonly Action<uint> reveal;
    private readonly Action<uint> flag;
    private CellTile[] tiles = Array.Empty<CellTile>();
    private int boardWidth;
    private int boardHeight;

    public BoardView(Func<bool> canInteract, Func<bool> flagMode, Func<uint, bool> isPending,
        Action<uint> reveal, Action<uint> flag)
    {
        this.canInteract = canInteract;
        this.flagMode = flagMode;
        this.isPending = isPending;
        this.reveal = reveal;
        this.flag = flag;
    }

    protected override void LoadComplete()
    {
        base.LoadComplete();
        InternalChildren = new Drawable[]
        {
            new LazerPanel(MinersColours.Surface.Opacity(0.5f)) { RelativeSizeAxes = Axes.Both },
            grid,
        };
    }

    public void UpdateBoard(RoomSnapshot snapshot)
    {
        if (boardWidth != snapshot.Config.Width || boardHeight != snapshot.Config.Height ||
            tiles.Length != snapshot.Cells.Count)
        {
            rebuild(snapshot);
        }

        bool interactive = canInteract();
        for (int i = 0; i < tiles.Length; i++)
            tiles[i].UpdateCell(snapshot.Cells[i], isPending(snapshot.Cells[i].Index), interactive);
    }

    protected override void Update()
    {
        base.Update();
        if (grid.Width <= 0 || grid.Height <= 0 || DrawSize.X <= 0 || DrawSize.Y <= 0)
            return;

        float scale = Math.Min((DrawSize.X - 34) / grid.Width, (DrawSize.Y - 34) / grid.Height);
        grid.Scale = new Vector2(Math.Clamp(scale, 0.05f, 1.5f));
    }

    private void rebuild(RoomSnapshot snapshot)
    {
        boardWidth = snapshot.Config.Width;
        boardHeight = snapshot.Config.Height;
        grid.Clear();
        grid.Size = new Vector2(boardWidth * tile_step - 2, boardHeight * tile_step - 2);
        tiles = new CellTile[snapshot.Cells.Count];

        for (int i = 0; i < tiles.Length; i++)
        {
            var cell = new CellTile(canInteract, flagMode, reveal, flag)
            {
                Size = new Vector2(tile_size),
                Anchor = Anchor.TopLeft,
                Origin = Anchor.Centre,
                Position = new Vector2((i % boardWidth) * tile_step + tile_size / 2,
                    (i / boardWidth) * tile_step + tile_size / 2),
            };
            tiles[i] = cell;
            grid.Add(cell);
        }
    }

    private partial class CellTile : Container
    {
        private readonly Box background;
        private readonly SpriteText label;
        private readonly Func<bool> canInteract;
        private readonly Func<bool> flagMode;
        private readonly Action<uint> reveal;
        private readonly Action<uint> flag;
        private CellView cell = new();
        private bool interactive;

        public CellTile(Func<bool> canInteract, Func<bool> flagMode, Action<uint> reveal, Action<uint> flag)
        {
            this.canInteract = canInteract;
            this.flagMode = flagMode;
            this.reveal = reveal;
            this.flag = flag;
            Masking = true;
            CornerRadius = 6;
            BorderThickness = 0;
            Children = new Drawable[]
            {
                background = new Box { RelativeSizeAxes = Axes.Both },
                label = Text.Create("", 20, true).With(text =>
                {
                    text.Anchor = Anchor.Centre;
                    text.Origin = Anchor.Centre;
                }),
            };
        }

        public void UpdateCell(CellView value, bool pending, bool canPlay)
        {
            cell = value;
            interactive = canPlay;
            BorderThickness = pending ? 3 : 0;
            BorderColour = MinersColours.Yellow;

            if (cell.State == CellState.Revealed)
            {
                background.Colour = cell.Mine
                    ? MinersColours.Red.Opacity(0.65f)
                    : MinersColours.ForPlayer(cell.Player).Opacity(0.24f);
                label.Text = cell.Mine ? "*" : cell.Adjacent > 0 ? cell.Adjacent.ToString() : "";
                label.Colour = cell.Mine ? Color4.White : numberColour(cell.Adjacent);
            }
            else
            {
                background.Colour = cell.State == CellState.Flagged
                    ? MinersColours.PinkDark.Opacity(0.65f)
                    : MinersColours.SurfaceLight;
                label.Text = cell.State == CellState.Flagged ? "F" : "";
                label.Colour = cell.State == CellState.Flagged
                    ? MinersColours.ForPlayer(cell.Player)
                    : MinersColours.Text;
            }
        }

        protected override bool OnMouseDown(MouseDownEvent e)
        {
            if (!interactive || !canInteract())
                return base.OnMouseDown(e);

            if (e.Button == MouseButton.Right)
            {
                if (cell.State != CellState.Revealed)
                    flag(cell.Index);
                return true;
            }

            if (e.Button == MouseButton.Left)
            {
                if (flagMode() && cell.State != CellState.Revealed)
                    flag(cell.Index);
                else
                    reveal(cell.Index);
                return true;
            }

            return base.OnMouseDown(e);
        }

        protected override bool OnHover(HoverEvent e)
        {
            if (interactive)
                this.ScaleTo(1.09f, 120, Easing.OutQuint);
            return base.OnHover(e);
        }

        protected override void OnHoverLost(HoverLostEvent e)
        {
            this.ScaleTo(1, 180, Easing.OutQuint);
            base.OnHoverLost(e);
        }

        private static Color4 numberColour(byte adjacent) => adjacent switch
        {
            1 => MinersColours.Blue,
            2 => MinersColours.Green,
            3 => MinersColours.Pink,
            4 => MinersColours.Purple,
            5 => MinersColours.Red,
            6 => MinersColours.Blue,
            7 => MinersColours.Yellow,
            8 => Color4.White,
            _ => Color4.White,
        };
    }
}
