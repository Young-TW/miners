using osu.Framework.Extensions.Color4Extensions;
using osu.Framework.Graphics;
using osu.Framework.Graphics.Containers;
using osu.Framework.Graphics.Shapes;
using osuTK;

namespace Miners.Desktop.Graphics;

public partial class MinersBackground : CompositeDrawable
{
    public MinersBackground()
    {
        RelativeSizeAxes = Axes.Both;
        InternalChildren = new Drawable[]
        {
            new Box { RelativeSizeAxes = Axes.Both, Colour = MinersColours.Background },
            new Circle
            {
                Size = new Vector2(850),
                Position = new Vector2(-370, 390),
                Colour = MinersColours.Pink.Opacity(0.045f),
            },
            new Circle
            {
                Size = new Vector2(1000),
                Position = new Vector2(830, -560),
                Colour = MinersColours.Purple.Opacity(0.035f),
            },
            new Triangle
            {
                Size = new Vector2(500, 420),
                Position = new Vector2(510, 140),
                Rotation = 24,
                Colour = MinersColours.Pink.Opacity(0.018f),
            },
        };
    }

    protected override void LoadComplete()
    {
        base.LoadComplete();
        this.FadeInFromZero(600);
    }
}
