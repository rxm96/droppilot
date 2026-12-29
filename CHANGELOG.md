# Changelog

What changed in DropPilot, for the people who use it. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

Every change users notice gets a short line under `## [Unreleased]`, in the pull request that
makes it, under `### Added`, `### Changed`, `### Fixed` or `### Removed`. Write what users see,
not how the code changed, and write plain text: the app shows the lines as they are, without
Markdown. `npm run release:*` moves the lines under the next version, and the
GitHub Release (which the app's update history shows) is built from that section.

## [Unreleased]

## [5.0.5] - 2026-12-29

### Added

- DropPilot now also speaks Spanish, French, Italian, Polish, Portuguese (Brazil), Russian and Turkish. Pick your language under Settings, Appearance. Notifications and the tray menu follow it too.

### Fixed

- Drops of a game whose account is not linked on Twitch are no longer claimed and reported as claimed again on every start. Twitch only hands such a drop out after you link the account, so a fully watched one now shows as needing the link, in the drops list and in the needs you panel, and is claimed once the account is linked.

## [5.0.4] - 2026-12-29

### Fixed

- A drop that was already claimed is no longer reported as claimed again every time DropPilot starts: no new entry in the activity, no notification and no extra claim in Stats.

## [5.0.3] - 2026-12-29

### Changed

- German: a few texts read better, for example "Anmeldung läuft…" while signing in and "letzter Ping" under the channel name. English: the plan says "all done by 08:47 at the earliest".
- Settings: "Pick a stream automatically" and "Move on from stuck streams" now say what happens when they are off.
- The notification shortly before a drop is ready is titled "Drop almost done" instead of "Drop ending soon", like its setting.

### Fixed

- Title bar: hovering over minimize, maximize or close now highlights the whole button instead of a thin strip.
- Overview: while Twitch counts no minutes, the card no longer adds minutes by the clock or shows a
  ready time. After 4 minutes without a counted minute it says that the drop is not making progress.
- Overview: when the first drop check fails, the card says that the drops could not be loaded and
  that DropPilot tries again, instead of "Nothing to farm right now".
- Overview: with nothing to farm, the card says that none of your games has a drop to farm, and the
  plan no longer asks you to add games.
- Overview: while paused, the line under the card stays at "Paused by you" instead of changing to
  "Ready to watch" after two minutes.
- Overview: a long drop name no longer cuts the ready time out of the headline.
- Overview: from one hour up, the time left reads as hours and minutes (1h 40m left).
- Status bar: a break the autopilot takes by itself is called "on hold", not "paused". The drop
  count names the game it is about and is hidden while no game is farmed.
- Viewer counts and the daily average in Stats use the number format of the app language, not of
  Windows.
- The plan shows the return to a game you ranked higher at the right time: after the drop DropPilot is on, not after every drop of the lower game. The later times and "all done by" are right again, and the rule text in the Games view says the same.
- Drop details name the real reason a drop is not farmed. A missing account link is no longer explained as "not in your games"; that sentence only shows with the rule "Wait".
- Drop details no longer say a drop is claimed automatically when "Claim drops automatically" is off.
- The watched minutes in the plan table, like "20 / 120", stay on one line.
- When Twitch no longer accepts your login while DropPilot runs in the tray, you get a notification that the session expired. Before, farming stopped without a word. It follows the "Watching ran into an error" switch and also goes to your webhook.
- "Farm unlinked badge and emote campaigns" now also starts a campaign you have never watched. Before, it only worked for campaigns that already had minutes, and the Overview kept asking you to link the account.
- The activity list no longer says "higher-priority game live" when DropPilot only moved to another channel of the same game. It now says that the previous stream earned no drop minutes.
- When saving fails, the error message now shows in every view. Before, moving, adding or removing a game or changing the fallback rule just snapped back without a word.
- Settings: you can type the minutes for the "a drop is almost done" notification. Before, typing 30 saved 60.
- Keyboard: the focus stays in place after you pick a channel, move a game to the top or bottom, or remove a game. The channel picker and the color picker close when you tab out of them, and the color picker takes the focus when it opens.
- Typing a color code into the custom accent color no longer gets stuck after three characters.
- A dark custom accent color no longer makes buttons, links and the logo hard to read. DropPilot lightens it as much as needed.
- Dark theme: the small grey text on the highlighted row is easier to read.
- Games in a small window: the games you can add with one click now come right after your list, above the fallback rule.
- Settings: the Typography and Language dropdowns line up with the other controls.
- German: screen readers announce dragging a game in German.

## [5.0.2] - 2026-12-27

### Changed

- The line under the hero that says what the autopilot is doing, and its "why" and "next", are
  written in plain words in English and German, without terms from inside the app.
- German: the stats page is called "Stats" everywhere, also in the settings.
- The buttons inside the filter bars, the entries in the dropdown menus and the close button of
  the settings error message have slightly tighter corners, so they sit evenly in their frame.

### Fixed

- A game you ranked higher is picked up again when it can be farmed: at once when nothing is being watched, otherwise as soon as the current drop is done. Before, one stall on your top game could keep DropPilot on a lower game until every drop there was finished.
- Drops that only count on certain channels are no longer skipped when those channels are not among the 20 biggest streams of the game. DropPilot now also checks the allowed channels themselves.
- When Twitch fails or limits requests, DropPilot waits longer after each failed try (2, 4, 8 minutes, up to an hour) instead of asking again every 2 minutes, and it waits as long as Twitch asks.
- "Install and restart" opens the window again after the update. When DropPilot had been started
  with Windows, it came back only in the tray. The update to this version still behaves the old
  way; later updates open the window.
- Light theme: the "watching" pill, the count badge on the drops tab and the button that resets
  the stats are easier to read.
- German: the label "nächstes" no longer runs into the text next to it in the "why" details. It
  now says "danach".
- DropPilot now tries to renew an expired Twitch session by itself and keeps farming, instead of
  signing you out right away.
- A slow or failing connection to Twitch no longer freezes the overview, the log and the watch
  time while DropPilot checks your session.
- Changing a setting, opening the stats or signing out no longer makes the window hang for a
  moment on a slow or busy disk.
- The "drop ending soon" alert goes by the same minutes the overview shows. It could come late
  when another drop of the same campaign was fully watched but not claimed yet.

## [5.0.1] - 2026-12-26

### Added

- The activity list keeps the last 50 events, also those from while the window was closed: claimed
  drops, stream switches with their reason, new drops and watch errors. The overview shows the
  newest 5, the Stats page all of them. Signing out clears the list.
- While you sign in, the main window shows the code Twitch asks for, with a copy button, short
  steps, a button that brings the Twitch window to the front and a button to cancel.

### Changed

- The stream switch alert now also fires when DropPilot leaves a stream that earns no minutes.
- The plan table now says what really happens: drops of the watched campaign are tagged "at the same time", the first drop of the following game is tagged "after that", and game switches name their time. Times for other games and other campaigns read "earliest", and a game on a stall cooldown moves behind the others. While paused or without a live estimate, the plan shows how long to watch instead of clock times and hides the done time.
- DropPilot now opens on the Overview instead of the drops list.
- The light/dark theme switch is only in Settings now, no longer in the title bar.
- Game names show as Twitch spells them, and tab and panel titles use normal capitalization.
- The German texts now say "einlösen" everywhere for claiming a drop, and a few mixed German and English labels are plain German.
- The Overview says in one sentence when the current drop is ready, for example "Prime Vandal is ready around 06:44", with the minutes left beside it. It shows a time only while minutes are counting; when paused or when no progress is coming in, it says so instead.
- The log file now also records problems outside the watch engine: a failed notification or
  webhook, a failed update check, an autostart error and the result of taking over version 4
  data. It never contains the webhook address.
- Pause and resume now live in one place, the autopilot button at the top right, which shows a pause or play icon.
- The Engine box is gone from the Overview. When DropPilot waits before it tries a game again, the Overview says why and for how long.

### Fixed

- The message after a drop is claimed and the messages after a failed, cancelled or expired login
  now show in the app's language.
- Opening the window no longer adds a false "Started watching" line to the activity feed.
- The log file no longer stops growing while another program, such as an editor or a virus
  scanner, has it open.
- Signing in: when Twitch asks DropPilot to check less often, it now waits longer between its
  checks for the rest of the sign-in.
- Light theme: dim text, green, red and amber status text and violet accent text are darker and easier to read, and the faint dot pattern behind the app is gone.
- DropPilot looks for new drop campaigns once an hour again. Before, every stream switch started
  the hour over, so with frequent switches a new campaign could go unnoticed for a long time.
- Importing settings applies the theme, accent color and font right away.
- A webhook address can no longer pass the message on to an address on your own PC or home
  network through a redirect. Redirects are not followed any more.
- One broken drop campaign on Twitch no longer stops the whole inventory from loading. The other
  campaigns load and farming goes on.
- Without internet, DropPilot no longer asks Twitch for the channel list over and over. It waits
  longer after each failed try. A game whose channel list Twitch cannot find is skipped for the
  next game.
- After a short sign-in hiccup at Twitch, DropPilot no longer stops farming with an empty drops
  list for up to an hour. It keeps the drops and the stream and loads the list again after
  2 minutes.
- If a setting cannot be saved, its switch goes back to the saved value and an error shows at the
  top of the settings page.
- The update check and download no longer hang after sleep or a network change. They fail after a
  while, and the next check runs as planned.
- Switching to another tab now opens it at the top, instead of keeping the scroll position of
  the tab before.
- The window itself no longer scrolls on a long games or drops list. Before, a second scrollbar
  showed and the top bar could slide out of view, with an empty strip at the bottom.
- In the light theme, text in a light accent color, such as amber, is now easy to read.
- If claiming a drop fails, DropPilot tries again at the time it shows, instead of up to an hour
  later.
- The Games page no longer says "Every game with drops is already in your list" when it has no
  drop data. It now says to sign in, that the games could not be loaded (with a button to try
  again), or that no game has drops right now.
- If nobody streams the game at the top of your list, DropPilot no longer waits on it forever. It
  farms the next game and tries the top game again later.
- In campaigns where one drop unlocks the next, DropPilot no longer leaves the game when a drop
  is done. It stays on the channel and goes on with the next drop.
- Opening Drops, Games, Stats or the settings for the first time no longer shows an empty page
  for a moment. The page is there right away.

## [5.0.0] - 2026-12-18

### Changed

- DropPilot is rewritten in Rust and no longer runs on Electron. The screens are much the same,
  and what runs behind them is completely new.
- Far less memory: about 15 to 30 MB in the tray instead of almost 400 MB.
- Hardly any CPU while it farms in the background.
- The window reacts faster.
- The installer is 3 MB instead of 114 MB.
- Closing the window to the tray really closes it. Farming, claiming and notifications go on
  without it.
- You update as usual: your login, settings and stats move over by themselves.

### Removed

- The macOS version. DropPilot is for Windows only now. 4.2.3 was the last version for macOS.

## [4.2.3] - 2026-12-16

### Fixed

- Logging in to Twitch works again. Twitch had started rejecting new logins, and the login page now has your code filled in already.

## [4.2.2] - 2026-12-10

### Fixed

- Security fixes: updated the connection component DropPilot uses for live Twitch events and
  the build tools, closing several known vulnerabilities.

## [4.2.1] - 2026-11-11

### Fixed

- Security fixes: DropPilot now runs on an updated Electron and update component that close
  several known vulnerabilities.

## [4.2.0] - 2026-11-07

### Added

- "Copy report" on the debug screen copies the app version, the current state and the recent
  log in one go, ready to paste into a bug report.

### Changed

- Clicking a drop opens its details right in the drops list instead of a side panel. They say
  why the drop has its status, when it will be ready, when the campaign ends (with the date),
  and offer only the actions that fit: link account, add to games, or open the campaign on
  Twitch.
- Updates download in the background while you keep using the app. The title bar shows the
  progress. When the update is ready, a window shows what's new and lets you restart now or
  later. Later installs it the next time DropPilot quits.
- The debug screen is easier to read: one status strip, a compact table for the live tracker,
  and a denser event log with level filters.

### Fixed

- The update window showed no release notes.
- Drop details showed "ends 0s ago" for campaigns that were still running.
- Scrollbars match the app's colors and no longer leave a gap under the top bar. In light mode
  they no longer have a dark track.
- The demo mode hint and the debug tools section in Settings are now shown in German when
  the app is set to German.
- In German, the overview shows "letzter Ping vor 13 s" and the activity times in German
  instead of "13s ago".

## [4.1.0] - 2026-11-07

### Added

- A "plan · today" table on the overview shows when each drop will be ready, in the order
  they get farmed, when the app switches to the next game, and which drops are blocked and why.
- An autopilot button in the top bar shows whether DropPilot is running or paused, on every
  screen. Click it to pause or resume.
- "Switch channel" on the overview lists the live channels for the current game. Pick one to
  watch it, or press "auto" to let DropPilot choose again.
- A "needs you" panel on the overview appears only when you have to do something: claim
  finished drops, link a game account, or sign in again. The drops tab shows how many.

### Changed

- The overview shows when a drop will be ready as a clock time with the minutes left.
- The Control screen is merged into the overview. Tabs are now overview, drops, games and stats.
  Settings opens from the gear in the top bar.
- The overview's engine panel uses plain words: next drop check, channels with drops, and how
  long it has been running. The "why / next" explanation opens from the same panel.
- The drops screen groups drops by game, in the order DropPilot farms them, and shows when
  each drop will be ready. Each game shows its place in your games list, its campaign and when
  it ends. Games you have not added get an "add to games" button.
- The drops filter is now all, farming, needs you, claimed and not farmed, with a count for
  each. Expired campaigns are collected in a folded section at the bottom.
- Drops use the same status words everywhere: watching, next, queued, needs link, ready to
  claim, claimed and not farmed. "Live" now only ever means a live channel.
- The games screen shows your order next to the other games that have drops. Each of your
  games shows how many drops are left, when its campaign ends, and whether it is being farmed
  right now or needs an account link. Reorder with the up and down buttons or by dragging, and
  add a game with drops in one click instead of picking it from a list.
- "Strict priority order" is now a plain choice for when none of your games can be farmed:
  wait, or farm other games meanwhile.
- The stats screen shows watch time per day as bars, for the last 7, 30 or 90 days, with the
  total and the daily average. Your best streak sits next to the current one, and the activity
  calendar shows the last 26 weeks, one row per weekday.
- "Reset stats" moved from the stats screen to Settings, under advanced. It still asks before
  deleting anything.
- Settings is one page with an index on the left (autopilot, notifications, appearance, app,
  account & updates, advanced) instead of seven tabs. Every option has a plain name and a short
  description.
- The option for unlinked campaigns with badge or emote rewards is now under autopilot and says
  what it does: farm those campaigns without a linked game account.
- Sentences, descriptions and messages are set in the regular typeface across the app,
  including the debug view and the update window. The monospace font stays for numbers, times,
  status words, tabs and buttons, and button labels are lowercase everywhere ("sign in",
  "sign in again", "cancel").

### Removed

- The always-visible "claim now" button. Claiming now happens in the "needs you" panel when
  there is something to claim.
- The drops screen's game picker, column sorting and pages. Search covers drop, game and
  campaign names, and all drops are on one page.
- The current target, live in queue and top slot numbers on the games screen. The overview
  shows what is being farmed.

### Fixed

- Drops that became ready to claim are no longer shown as claimed before the claim actually
  went through. If a claim fails, or auto-claim is off, the drop stays available to claim.
- Finished drops can still be claimed during the 24 hours after their campaign ends.
- Logging out and back in with a different Twitch account no longer keeps using the previous
  account. Logging out also signs the login window out of Twitch.
- A damaged settings or stats file is now restored from its backup instead of being reset to
  defaults.
- "Check for updates" no longer offers an older or skipped version.
- Moving a game up the priority list now switches to it right away.
- Priority games now match regardless of upper/lower case.
- The overview's progress now shows the drop you are watching, instead of the whole game's
  progress, so it matches the queue below it.
- The drop details panel now shows the watched and required time, instead of only the
  words "watched · required".
- Exporting or importing settings shows a readable message instead of an internal text key.
- In demo mode, Settings shows the demo account, as the top bar does, instead of "Not signed
  in".
- In light mode, the count on the drops tab, the knob of the on/off switches, the check on the
  selected accent color and the empty days in the stats calendar are easy to see.
- DropPilot no longer logs you out at random while it is busy talking to Twitch, and a token
  refresh can no longer be lost.
- A drop is no longer claimed and counted twice when auto-claim and "Claim now" run at the
  same time.
- When Twitch rejects the live drop connection, DropPilot retries with increasing pauses instead
  of every two seconds.
- After you stop a game and then edit the priority list, DropPilot no longer rapidly starts and
  stops that game.
- When a stream stalls, DropPilot no longer switches back to the channel that just stalled, and
  gives the new channel a few minutes to start counting.
- A brief error while refreshing the channel list no longer stops the stream you are watching.

## [4.0.0] - 2026-11-06

### Fixed

- Drop progress counts again. Twitch changed how it credits watch time: DropPilot's watch pings
  were still accepted, but no minutes were added, so drops stopped progressing. DropPilot now
  watches streams the way the Twitch player does, and progress goes up every minute again.
- Update recommended: version 3.4.9 and older no longer earn drop progress.

### Changed

- The engine now checks in with the watched stream about every 20 seconds instead of once a
  minute. Watch-time stats still count one minute per minute watched.
