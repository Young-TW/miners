using Miners.Desktop.Graphics;
using osu.Framework.Graphics;
using osu.Framework.Graphics.Containers;
using osuTK;

namespace Miners.Desktop.Screens;

public partial class HelpScreen : MinersScreen
{
    protected override void LoadComplete()
    {
        base.LoadComplete();
        InternalChildren = new Drawable[]
        {
            Text.Create("how to play.", 48, true)
                .With(text => text.Position = new Vector2(90, 55)),
            Text.Create("One field. Fast thinking. Teamwork.", 21, colour: MinersColours.Muted)
                .With(text => text.Position = new Vector2(94, 119)),
            new HelpPanel("01", "reveal", "Left-click a hidden cell. A zero opens its whole empty\nregion; numbers count the mines around a cell.", MinersColours.Pink)
                { Position = new Vector2(90, 190) },
            new HelpPanel("02", "flag & chord", "Right-click to flag. Once a revealed number has the same\nnumber of adjacent flags, left-click it to chord.", MinersColours.Purple)
                { Position = new Vector2(90, 350) },
            new HelpPanel("03", "win together", "Shared board: highest team score wins. Team race: every\nteam gets identical mines; fastest finish ranks first.", MinersColours.Blue)
                { Position = new Vector2(90, 510) },
            new LazerPanel(MinersColours.SurfaceLight)
            {
                Position = new Vector2(810, 190),
                Size = new Vector2(440, 442),
                Children = new Drawable[]
                {
                    Text.Create("SCORING", 16, true, MinersColours.Pink)
                        .With(text => text.Position = new Vector2(30, 28)),
                    Text.Create("+1", 42, true)
                        .With(text => text.Position = new Vector2(30, 74)),
                    Text.Create("every safe reveal", 18, colour: MinersColours.Muted)
                        .With(text => text.Position = new Vector2(98, 91)),
                    Text.Create("-5", 42, true)
                        .With(text => text.Position = new Vector2(30, 146)),
                    Text.Create("hit a mine", 18, colour: MinersColours.Muted)
                        .With(text => text.Position = new Vector2(98, 163)),
                    Text.Create("+10", 42, true)
                        .With(text => text.Position = new Vector2(30, 218)),
                    Text.Create("correct final flag", 18, colour: MinersColours.Muted)
                        .With(text => text.Position = new Vector2(112, 235)),
                    Text.Create("Server-authoritative, always.\nRace mode adds first-reveal and speed bonuses.\nMarking every mine does not finish a board;\nreveal every safe cell.", 18, colour: MinersColours.Muted)
                        .With(text => text.Position = new Vector2(30, 310)),
                },
            },
            new LazerButton("back", MinersColours.SurfaceLight)
            {
                Position = new Vector2(90, 25),
                Size = new Vector2(120, 42),
                Anchor = Anchor.TopRight,
                Origin = Anchor.TopRight,
                X = -90,
                Action = Game.ReturnHome,
            },
        };
    }

    private partial class HelpPanel : LazerPanel
    {
        public HelpPanel(string number, string heading, string description, Color4 accent)
        {
            Width = 660;
            Height = 135;
            Children = new Drawable[]
            {
                Text.Create(number, 54, true, accent.Opacity(0.55f))
                    .With(text => text.Position = new Vector2(25, 32)),
                Text.Create(heading, 27, true, accent)
                    .With(text => text.Position = new Vector2(120, 20)),
                Text.Create(description, 18, colour: MinersColours.Muted)
                    .With(text => text.Position = new Vector2(120, 62)),
            };
        }
    }
}
