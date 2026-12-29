using osu.Framework;
using osu.Framework.Platform;

namespace Miners.Desktop;

public static class Program
{
    [STAThread]
    public static void Main()
    {
        using GameHost host = Host.GetSuitableDesktopHost("miners", new HostOptions
        {
            FriendlyGameName = "Miners",
        });
        using var game = new MinersGame();
        host.Run(game);
    }
}
