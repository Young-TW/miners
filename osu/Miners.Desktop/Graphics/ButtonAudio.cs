using osu.Framework.Audio;
using osu.Framework.Audio.Sample;
using osu.Framework.IO.Stores;

namespace Miners.Desktop.Graphics;

/// <summary>
/// Shared, lightweight feedback for actionable controls. The sample store is
/// owned by <see cref="AudioManager"/> and follows the game-wide effect volume.
/// </summary>
public sealed class ButtonAudio
{
    private readonly Sample hover;
    private readonly Sample click;
    private readonly Sample menuClick;

    public ButtonAudio(AudioManager audio)
    {
        var resources = new NamespacedResourceStore<byte[]>(
            new DllResourceStore(typeof(ButtonAudio).Assembly), @"Resources/Audio");
        var samples = audio.GetSampleStore(resources);

        hover = load(samples, "button-hover");
        click = load(samples, "button-click");
        menuClick = load(samples, "menu-click");

        // Limit repeated hover sounds without affecting simultaneous clicks.
        hover.PlaybackConcurrency.Value = 1;
        click.PlaybackConcurrency.Value = 3;
        menuClick.PlaybackConcurrency.Value = 2;
    }

    public void PlayHover() => hover.Play();

    public void PlayClick() => click.Play();

    public void PlayMenuClick() => menuClick.Play();

    private static Sample load(ISampleStore samples, string name) =>
        samples.Get(name) ?? throw new FileNotFoundException($"Missing embedded UI sound: {name}.wav");
}
