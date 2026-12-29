# UI sounds

These three mono, 44.1 kHz, 16-bit PCM WAV files were synthesised specifically for Miners. They contain original mathematical waveforms only; no osu! or third-party audio samples are used.

- `button-hover.wav`: a quiet 60 ms hover cue.
- `button-click.wav`: a short 95 ms general-button click.
- `menu-click.wav`: a slightly fuller 150 ms main-menu and logo click.

The files are embedded into `Miners.dll`. Playback goes through osu!framework's `AudioManager`, so the framework-wide effect volume and output-device settings apply.
