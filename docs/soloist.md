# Playing through Spotify Soloist

Psst can play through [Spotify Soloist](https://developer.spotify.com/documentation/soloist), Spotify's official player without a user interface.
You keep using Psst as before, Soloist runs in the background and produces the sound.

- [Do I need this?](#do-i-need-this)
- [Setting it up](#setting-it-up)
- [Everyday use](#everyday-use)
- [When something goes wrong](#when-something-goes-wrong)
- [Limitations](#limitations)
- [Your API key](#your-api-key)
- [How it works](#how-it-works)

## Do I need this?

Only if Psst loads your library but no track plays, and the log says:

```
Spotify refused the audio key for this track
```

Spotify refuses these keys to more and more accounts, see [#766](https://github.com/jpochyla/psst/issues/766).
Soloist brings its own access to the audio, so it is not affected.
Without an API key for Soloist, Psst uses its built-in player as always.

## Setting it up

You need:

- Spotify Premium
- macOS on Apple silicon, Linux, or Windows on x86_64
- A Spotify app on a phone, tablet, or computer in the same network, for step 3 only

### 1. Download Soloist

Open the **Account** tab in Psst's preferences and click **Download Soloist**.
Psst gets the current version directly from Spotify.

### 2. Enter your API key

1. Click **Get API Key**. The [Soloist dashboard](https://developer.spotify.com/dashboard/soloist) opens in your browser.
2. Generate a key and copy it.
3. Paste it into **API Key** and click **Play through Soloist**.

Psst now asks you to open Spotify.

### 3. Pair it with your account

1. Open the Spotify app and start any track.
2. Open the list of devices and pick **Psst**.

Psst says "Spotify Soloist is ready." and you can close the Spotify app.
You have to do this only once.

## Everyday use

Use Psst as before. Soloist starts and stops together with it.

- **Updating:** Every Soloist version expires after 90 days. Click **Update Soloist** in the account preferences to get a new one.
- **Going back:** Click **Stop Using Soloist** to return to the built-in player.
- **Other devices:** While Psst is running, it shows up as a device in your Spotify apps. If you move the playback to another device, Psst shows it as paused. Press play in Psst to get it back.

## When something goes wrong

| Message | What to do |
| --- | --- |
| Spotify Soloist is not installed. | Click **Download Soloist**. |
| Spotify rejected the Soloist API key. | Click **Stop Using Soloist** and enter the key again, or generate a new one. |
| Spotify Soloist did not take the API key. | Check the key for spaces, then click **Update Soloist**. |
| This version of Spotify Soloist has expired. | Click **Update Soloist**. |
| Open Spotify on your phone or computer once... | Pair it, see [step 3](#3-pair-it-with-your-account). |
| Another Spotify Soloist is already using Psst's Soloist folder. | Quit the other Psst. |

If **Psst** is missing from the list of devices, make sure that both devices are in the same network, and that Psst is running.

Soloist's own log is `soloist/soloist.log` in Psst's config folder, on macOS `~/Library/Application Support/Psst`.

## Limitations

- Local files cannot be played.
- Psst's audio quality setting has no effect. Soloist has no documented setting for it.
- Tracks follow each other without a gap, but podcast episodes may not.
- A change to the queue in the last 20 seconds of a track may interrupt the transition to the next one.

## Your API key

The key is stored in Psst's `config.json`, next to your Spotify login. On macOS and Linux, only your user can read this file.
Psst passes it to Soloist through standard input, so it does not show up in the list of processes.

## How it works

This part is for developers. The code is in [`psst-core/src/player/soloist`](../psst-core/src/player/soloist).

| File | Purpose |
| --- | --- |
| `mod.rs` | `SoloistPlayer`, which takes the same commands and sends the same events as `Player` |
| `daemon.rs` | Starts and stops the process and explains why it has quit |
| `connection.rs` | Thread that talks to Soloist's local WebSocket |
| `protocol.rs` | The messages |
| `install.rs` | The download |

**Psst stays in charge of the queue.** Soloist can neither load a list of tracks nor remove one from its queue.
So Psst gives it one track at a time and adds the following one 20 seconds before the end, which keeps the transition gapless.
If something else plays than expected, somebody uses another Spotify app, and Psst lets go.

**Trying it without Spotify:** `PSST_SOLOIST_BIN` makes Psst run another executable instead of the downloaded one, such as a script that imitates Soloist.

**Not redistributed:** Psst does not contain Soloist. Everybody downloads it from Spotify.

**Tested so far:** macOS on Apple silicon with Soloist 2.0.0.41. Linux and Windows are untested.
