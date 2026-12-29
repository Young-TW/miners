using Miners.Desktop.Graphics;
using Miners.Desktop.Networking;
using osu.Framework.Allocation;
using osu.Framework.Graphics;
using osu.Framework.Graphics.Containers;

namespace Miners.Desktop.Screens;

public abstract partial class MinersScreen : CompositeDrawable
{
    [Resolved]
    protected MinersGame Game { get; private set; } = null!;

    [Resolved]
    protected MinersClient Client { get; private set; } = null!;

    [Resolved]
    protected ButtonAudio Sounds { get; private set; } = null!;

    protected MinersScreen()
    {
        RelativeSizeAxes = Axes.Both;
    }
}
