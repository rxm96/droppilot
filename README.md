<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/brand/banner-dark.png" />
  <img src="docs/brand/banner-light.png" width="100%" alt="DropPilot" />
</picture>

### Collect your Twitch Drops without watching a single stream.

DropPilot runs quietly in the background, watches the right channels for you and claims your rewards.<br />
It always tells you what it's doing and when each drop will be ready.

**Version 5 is rewritten in Rust:** a 3 MB download, and about 15 to 30 MB of memory while it farms in the tray.

<p>
<a href="https://github.com/rxm96/droppilot/releases/latest"><img src="https://img.shields.io/badge/Download%20for%20Windows-a78bfa?style=for-the-badge&logo=windows&logoColor=white" alt="Download for Windows" /></a>
</p>

<p>
<a href="https://github.com/rxm96/droppilot/releases/latest"><img src="https://img.shields.io/github/v/release/rxm96/droppilot?sort=semver&label=latest&color=a78bfa" alt="Latest release" /></a>
<a href="https://github.com/rxm96/droppilot/releases"><img src="https://img.shields.io/github/downloads/rxm96/droppilot/total?color=a78bfa" alt="Downloads" /></a>
<img src="https://img.shields.io/badge/platform-Windows-a78bfa?logo=windows" alt="Platform: Windows" />
<a href="https://github.com/rxm96/droppilot/actions/workflows/build.yml"><img src="https://github.com/rxm96/droppilot/actions/workflows/build.yml/badge.svg" alt="Build" /></a>
<a href="LICENSE"><img src="https://img.shields.io/github/license/rxm96/droppilot?color=a78bfa" alt="License: MIT" /></a>
</p>

<p>
<a href="#features">Features</a> ·
<a href="#how-it-works">How it works</a> ·
<a href="#install">Install</a> ·
<a href="#faq">FAQ</a> ·
<a href="#for-developers">For developers</a>
</p>

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/overview-light.png" />
  <img src="docs/screenshots/overview-dark.png" alt="DropPilot overview: the drop being farmed, when it will be ready, and the plan for the rest of the day" />
</picture>

</div>

## Features

<table>
<tr>
<td width="50%" valign="top"><img src="docs/brand/feat-watching.svg" width="20" align="top" /> <strong>Hands-off farming</strong><br />Picks a live channel with drops, switches when a stream goes offline and moves on from stuck streams by itself.</td>
<td width="50%" valign="top"><img src="docs/brand/feat-autoclaim.svg" width="20" align="top" /> <strong>Auto-claim</strong><br />Finished drops are claimed as soon as Twitch allows it.</td>
</tr>
<tr>
<td valign="top"><img src="docs/brand/feat-priority.svg" width="20" align="top" /> <strong>Your order, your games</strong><br />Put your games in order and DropPilot farms them from top to bottom.</td>
<td valign="top"><img src="docs/brand/feat-inventory.svg" width="20" align="top" /> <strong>A clear plan</strong><br />Every drop with a clock time for when it's ready, not a vague percentage.</td>
</tr>
<tr>
<td valign="top"><img src="docs/brand/feat-alerts.svg" width="20" align="top" /> <strong>Notifications</strong><br />Desktop alerts for claimed drops, new drops, drops that are almost done, and errors.</td>
<td valign="top"><img src="docs/brand/feat-discord.svg" width="20" align="top" /> <strong>Discord messages</strong><br />Optional webhook messages, also while the window is closed.</td>
</tr>
<tr>
<td valign="top"><img src="docs/brand/feat-login.svg" width="20" align="top" /> <strong>Safe sign-in</strong><br />You sign in on Twitch's own page. DropPilot doesn't read or store your password.</td>
<td valign="top"><img src="docs/brand/feat-demo.svg" width="20" align="top" /> <strong>Demo mode</strong><br />Try the whole app with sample data, no Twitch account needed.</td>
</tr>
</table>

## How it works

1. **Sign in with Twitch.** DropPilot opens Twitch's own sign-in page in a separate window and doesn't read or store your password.
2. **Pick your games.** Put the games you want drops for in order. DropPilot farms them from top to bottom.
3. **Leave it running.** Close the window and it keeps going from the tray. Drops are claimed automatically when they're ready.

No video is downloaded. DropPilot only asks Twitch for the stream the way a player does and skips the picture, so it barely uses bandwidth or CPU.

## A closer look

### Always know what's happening

The overview answers three questions at a glance:

- **What is being farmed right now?**
- **When will it be ready?** Shown as a clock time, not a vague percentage.
- **Do I need to do anything?**

`plan · today` lists every upcoming drop with its ready time and shows when DropPilot will switch to your next game. A **needs you** panel appears only when something actually needs you: a game account to link, a drop to claim, or a sign-in that expired.

### Hands-off, but never out of your control

- **Pause** from the autopilot button on any screen.
- **Switch channel** to pick a specific stream yourself, then hand control back with **auto**.
- **Stuck streams are handled for you.** When a stream goes offline or stops counting progress, DropPilot moves on by itself.

<table>
<tr>
<td width="50%"><img src="docs/screenshots/drops.png" alt="Drops view grouped by game" /></td>
<td width="50%"><img src="docs/screenshots/games.png" alt="Games view with your farming order" /></td>
</tr>
<tr>
<td><strong>Drops.</strong> Every drop from every campaign, grouped by game in the order they get farmed, with progress, ready time and when the campaign ends.</td>
<td><strong>Games.</strong> Your farming order. Add a game, move it up or down, and decide what happens when none of your games can be farmed: wait, or farm other games meanwhile.</td>
</tr>
</table>

### Light enough to forget

Version 5 is a new app under the same interface. It used to run on Electron, which keeps a whole browser open even when you can't see it. Now a small Rust program does the work, and closing the window really closes it.

|                    | Version 4 (Electron) | Version 5 (Rust)  |
| ------------------ | -------------------- | ----------------- |
| Memory in the tray | about 385 MB         | about 15 to 30 MB |
| Download           | 114 MB               | 3 MB              |

<sub>Measured on one Windows 11 PC. The window itself needs more while it's open.</sub>

Coming from version 4? It's a normal update: your login, settings and stats move over, and the old version is removed.

### And also

- **Stats.** Drops claimed, hours watched for you, streaks and a calendar of your activity.
- **Light and dark theme.** Pick your own accent color and font pair.
- **English and German.**
- **Updates.** Automatic updates, with a stable and a preview channel.

<p align="center"><img src="docs/screenshots/settings.png" width="80%" alt="Settings on one page, in plain language" /></p>

## Install

DropPilot runs on Windows. Download `DropPilot-Setup-x.y.z.exe` from the [latest release](https://github.com/rxm96/droppilot/releases/latest) and run it. The installer isn't code-signed yet, so Windows SmartScreen may warn you. Click **More info → Run anyway**. From then on DropPilot offers you new versions by itself.

> [!NOTE]
> Version 5 is in its final round of testing. Until it's out, the download button gives you version 4, which updates itself to version 5 on release. To try version 5 now, get the newest `5.0.0-rc` from [all releases](https://github.com/rxm96/droppilot/releases).

The last version for macOS is [4.2.3](https://github.com/rxm96/droppilot/releases/tag/v4.2.3). It gets no updates any more.

## Privacy

DropPilot has no account, no analytics and no tracking. It only talks to:

- **Twitch**, to farm and claim your drops,
- **GitHub**, to check for updates,
- **your Discord webhook**, if you set one up.

Your login and settings stay on your PC.

## FAQ

<details>
<summary><strong>Is this allowed by Twitch?</strong></summary>

DropPilot automates watching, which Twitch doesn't officially support. It is built to stay quiet:

- It checks your drop inventory about once an hour.
- It listens to the same live events the Twitch website uses.
- It never streams video.

Still, use it at your own risk.

</details>

<details>
<summary><strong>Does my PC have to stay on?</strong></summary>

Yes. DropPilot farms while it's running. You can close the window: it keeps working from the system tray. You can also start it with Windows in Settings.

</details>

<details>
<summary><strong>Why does a drop say "needs link"?</strong></summary>

Some games only give you the reward once your game account is connected to Twitch. DropPilot skips those drops until you link the account, and shows a **link account** button that opens Twitch's connection page.

</details>

<details>
<summary><strong>Why isn't it watching my first game?</strong></summary>

If a game higher on your list gets new drops, DropPilot finishes its current game first, so it doesn't hop back and forth. If you move a game up yourself, it switches right away. The plan on the overview shows what comes next and when. To farm only your own games, choose **Wait** under Games.

</details>

<details>
<summary><strong>Which games does it support?</strong></summary>

It supports any game with an active Twitch Drops campaign. New campaigns show up automatically.

</details>

## For developers

<details>
<summary><strong>Build from source, project layout, contributing</strong></summary>

You need [Node.js](https://nodejs.org) and [Rust](https://rustup.rs) with the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

```bash
npm install
npm run dev   # the app with hot reload
```

| Command                           | Purpose                                                         |
| --------------------------------- | --------------------------------------------------------------- |
| `npm run dev`                     | Run the app with hot reload                                     |
| `npm run tauri:build`             | Build the Windows installer (needs your own update signing key) |
| `npm test`                        | Run the UI and script tests (Vitest)                            |
| `cargo test` in `src-tauri`       | Run the Rust tests                                              |
| `npm run typecheck`               | Type-check the TypeScript code                                  |
| `npm run lint` / `npm run format` | ESLint / Prettier                                               |

The app has two parts:

- **`src-tauri`** is the app itself, in Rust: the watch engine, the Twitch integration (GQL client, live PubSub events, channel tracking, watch pings), storage, notifications and updates. It runs without a window.
- **`src/renderer`** is the React UI. It shows what the Rust engine does and sends it your clicks.

The watch engine (auto-select, auto-switch, stall recovery) is described in [`docs/watch-engine.md`](docs/watch-engine.md). Conventions, testing and the release process are in [`CONTRIBUTING.md`](CONTRIBUTING.md), and user-facing changes are tracked in [`CHANGELOG.md`](CHANGELOG.md).

Built with Rust, Tauri 2, React 19, TypeScript, Vite 7 and Tailwind CSS v4.

</details>

## Acknowledgements

DropPilot's approach to drop mining owes a lot to [**Twitch Drops Miner**](https://github.com/DevilXD/TwitchDropsMiner) by [DevilXD](https://github.com/DevilXD). Several core behaviors are derived from that project:

- watch pings without a video stream
- drop and campaign validation
- automatic channel switching
- PubSub-based progress tracking

Thank you to DevilXD and the Twitch Drops Miner contributors. Twitch Drops Miner is MIT-licensed (© 2024 DevilXD); its license is reproduced in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).

## License

MIT. See [`LICENSE`](LICENSE).

<sub>DropPilot is an independent project and is not affiliated with or endorsed by Twitch Interactive, Inc.</sub>
