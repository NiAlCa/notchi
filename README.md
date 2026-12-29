<p align="center"><img src="app/res/notchi.svg" width="96" alt=""></p>

<h1 align="center">Notchi</h1>

<p align="center"><b>A live notch for Windows.</b><br>
Your music, timers, tasks, files and batteries, one glance away at the top of the screen.</p>

<p align="center">
<a href="https://github.com/NiAlCa/notchi/releases/latest"><img src="https://img.shields.io/github/v/release/NiAlCa/notchi?label=release&color=ff8a3d" alt="Latest release"></a>
<a href="https://github.com/NiAlCa/notchi/actions/workflows/ci.yml"><img src="https://github.com/NiAlCa/notchi/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status"></a>
<img src="https://img.shields.io/badge/Windows-10%20%7C%2011-7b5cff" alt="Windows 10 and 11">
<img src="https://img.shields.io/badge/x64%20%7C%20arm64-2fbeb4" alt="x64 and arm64">
<a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-lightgrey" alt="MIT licence"></a>
</p>

<p align="center"><b>English</b> · <a href="README.es.md">Español</a></p>

<p align="center"><img src=".github/readme/notchi-en.webp" width="100%" alt="A screen with the notch at the top: it goes through music, lyrics, Pomodoro, water, shelf and tasks, closes, and shows that the headphones connected"></p>

<p align="center"><a href="#install">Install</a> · <a href="#pages">Pages</a> · <a href="#make-it-yours">Make it yours</a> · <a href="#your-privacy">Privacy</a> · <a href="#questions">Questions</a></p>

<table>
<tr>
<td width="25%" valign="top"><b>Light</b><br>About 4 MB, written in Rust. Closed and still, 0 % CPU.</td>
<td width="25%" valign="top"><b>Private</b><br>Nothing leaves your PC except lyrics lookups, only if you use them.</td>
<td width="25%" valign="top"><b>Out of the way</b><br>It never takes the keyboard on its own, and hides in full screen.</td>
<td width="25%" valign="top"><b>In your language</b><br>69 languages, right-to-left ones included.</td>
</tr>
</table>

<details>
<summary><b>More about these four</b></summary>

- **Light.** One program of about 4 MB, written in Rust, with no browser engine inside. Closed and with nothing moving, it uses 0 % CPU and, with the Classic style, 10 to 16 MB of memory.
- **Private.** Nothing leaves your PC except lyrics lookups, and only while the lyrics view is on.
- **Out of the way.** It never takes the keyboard on its own, and it hides during full-screen games, videos and presentations.
- **In your language.** 69 languages, right-to-left ones included, with dates and times as your Windows region writes them.

</details>

## Install

1. Open [**Rusty Files**](https://github.com/gelenmedya/rustyfiles) → **Add-ons** → **Notchi** → **Install**.
2. Press **Open**.
3. Go through the short setup, or close it at any step: you can repeat it from Settings → General. Notchi only starts with Windows if you say yes.

<details>
<summary><b>Updates, and how to open Settings</b></summary>

Rusty Files keeps it up to date; Notchi never updates itself. After an update, a window shows what's new, once. To open Settings, click the gear next to the page icons, at the bottom of the open notch, or right-click its icon in the taskbar tray.

</details>

<details>
<summary><b>Without Rusty Files</b></summary>

Download the zip for your PC from the [latest release](https://github.com/NiAlCa/notchi/releases/latest) (`x64` for most, `arm64` for ARM), unzip it where you want to keep it and open `notchi.exe`.

- It is not code-signed, so Windows may warn you before opening it. The release has a `SHA256SUMS.txt` to check your download.
- Opened this way it turns on **Start with Windows** the first time. Turn it off in Settings → General.
- New versions are up to you: download the new zip and replace the file.

</details>

## Point at it and it opens

Closed, it is a small clock with your battery. Move the pointer onto it and it opens; turn the wheel to change page. When something happens, like plugging in the charger, it tells you for a moment and goes back to being a clock.

<p align="center"><img src=".github/readme/icons-en.webp" width="700" alt="The pointer goes over the dots at the bottom of the notch and they turn into icons, one per page, with a gear at the end"></p>

The dots at the bottom of the open notch are the pages. Move the pointer onto them and they turn into icons, one per page, with a gear at the end: click an icon to go to that page, or the gear to open Settings.

## Pages

<table>
<tr>
<td width="50%" valign="top"><img src=".github/readme/music-en.webp" width="100%" alt="Music page: cover, title, progress bar and playback buttons"><br><b>Music</b><br>Cover, controls and volume. Click the song to go to its app or its tab.</td>
<td width="50%" valign="top"><img src=".github/readme/lyrics-en.webp" width="100%" alt="Lyrics next to the player, with the current line highlighted"><br><b>Lyrics</b><br>The words in time with the song. Click a line to jump there.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src=".github/readme/video-en.webp" width="100%" alt="Video page: wide thumbnail and 10-second buttons"><br><b>Video</b><br>The whole thumbnail, and 10 seconds back or forward.</td>
<td width="50%" valign="top"><img src=".github/readme/pomodoro-en.webp" width="100%" alt="Pomodoro page: ring, countdown and the icons for the countdown and the stopwatch"><br><b>Pomodoro</b><br>Focus and breaks, a countdown and a stopwatch.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src=".github/readme/shelf-en.webp" width="100%" alt="Shelf page with an image, two documents and a folder"><br><b>Shelf</b><br>Drop files on the notch, and drag them out anywhere.</td>
<td width="50%" valign="top"><img src=".github/readme/clipboard-en.webp" width="100%" alt="Clipboard page with the last copied texts, one of them pinned"><br><b>Clipboard</b><br>The last texts you copied, one click away.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src=".github/readme/water-en.webp" width="100%" alt="Water page: litres today, Drink button and hourly chart"><br><b>Water and counters</b><br>Today's total against your goal, and counters of your own.</td>
<td width="50%" valign="top"><img src=".github/readme/devices-en.webp" width="100%" alt="Devices page with the battery of a controller, a mouse, headphones and a keyboard"><br><b>Devices</b><br>The battery of your wireless devices. Off until you turn it on.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src=".github/readme/desktops-en.webp" width="100%" alt="Desktops page with three virtual desktops and the windows in each"><br><b>Desktops</b><br>Your virtual desktops and their windows. Off until you turn it on.</td>
<td width="50%" valign="top"><img src=".github/readme/resources-en.webp" width="100%" alt="System resources page: the processor with its last minute in a chart, and bars for memory, graphics and network"><br><b>System resources</b><br>Processor, memory, graphics, network and more. Off until you turn it on.</td>
</tr>
</table>

<details>
<summary><b>Each page in detail</b></summary>

- **Music.** Cover, progress bar you can click, playback and volume. For Spotify, YouTube in your browser and any player that shows up in Windows' media controls. **Click the cover or the title to go to its app**, and to its browser tab if it plays in one. With several apps playing, the one you mark as preferred wins; otherwise the one carrying a song, not an alert or a short sound. You can also set one as never shown.
- **Lyrics.** The words in time with the song. Click a line to jump there.
- **Video.** The whole thumbnail, 10 seconds back and forward, and a button that takes you to its window and its tab.
- **Pomodoro.** Focus and breaks, or your own cycle phase by phase, each with its time, colour and sound. Also a countdown and a stopwatch. They carry on after a restart.
- **Shelf.** Drop files and folders on the notch, and drag them out anywhere. Removing one never deletes the file.
- **Clipboard.** The last texts you copied. Click to copy again, pin the ones you reuse. What password managers mark as private is never saved.
- **Water and counters.** Today's total against your goal, an hourly chart and optional reminders. Add up to 12 counters of your own: coffees, breaks, steps…
- **Devices.** The battery of Bluetooth headphones and mice, Xbox controllers and some wireless mice and keyboards. Off until you turn it on.
- **Desktops.** Your Windows virtual desktops and the windows in each. Click a desktop to go to it, or a window to bring it to the front. Off until you turn it on.
- **System resources.** Processor, memory, graphics, network, disk, battery and uptime, in five views. By default it only measures while you look. Off until you turn it on.

</details>

### Tasks, with a planner

<p align="center"><img src=".github/readme/planner-en.webp" width="780" alt="The planner: December calendar on the left, the tasks of the day and those without a date on the right"></p>

Type a task and press Enter. Open the planner to see the month, drag a task to another day, and give it a time, a note, a colour list, a priority, tags, several alerts or a repeat of your own.

## It tells you, then leaves

<p align="center"><img src=".github/readme/notices-en.webp" width="100%" alt="Six notices that come and go: headphones connected, charging, low mouse battery, a task due, time to drink water and the volume"></p>

Headphones, charger, low battery, a task that is due, water, Internet lost and back; and small displays for volume, brightness, Caps Lock and keyboard language. Turn off the ones you don't want, choose their sound and how long they stay, or set Do not disturb and quiet hours.

## Closed, it shows what you want

<p align="center"><img src=".github/readme/closed-en.webp" width="100%" alt="The closed notch: the time and battery, a song with its cover, three pieces of your choice, and Bolitas, which blinks and falls asleep"></p>

When you leave the PC, **Bolitas** takes the clock's place: it blinks, looks around, falls asleep, and says hello when you come back.

<details>
<summary><b>Which pieces there are, and how they are written</b></summary>

Pick a piece for the left, the middle and the right: time, date, battery, song, timer, water, tasks, processor, memory, network… While a song plays, its cover takes the battery's place; you can turn that off. Choose how most pieces are written too: with their name, with an icon or just the figure.

</details>

## Make it yours

**Five styles**, from solid black to liquid glass. This is **Liquid**:

<p align="center"><img src=".github/readme/liquid-en.webp" width="100%" alt="The notch with the Liquid style opens over a colourful background, which shows through the glass"></p>

And these are the other four:

<table>
<tr>
<td width="50%" align="center"><img src=".github/readme/style-classic-en.webp" width="100%" alt="The music page with the Classic style"><br><b>Classic</b></td>
<td width="50%" align="center"><img src=".github/readme/style-smoke-en.webp" width="100%" alt="The music page with the Smoked style"><br><b>Smoked</b></td>
</tr>
<tr>
<td width="50%" align="center"><img src=".github/readme/style-frost-en.webp" width="100%" alt="The music page with the Frosted style"><br><b>Frosted</b></td>
<td width="50%" align="center"><img src=".github/readme/style-light-en.webp" width="100%" alt="The music page with the Light style"><br><b>Light</b></td>
</tr>
</table>

**Or your own skin.** Background, text, accents, border and shape. Three examples made with the editor's options:

<table>
<tr>
<td width="33%"><img src=".github/readme/skin-1-en.webp" width="100%" alt="A purple skin with a pink accent, on the Pomodoro page"></td>
<td width="33%"><img src=".github/readme/skin-2-en.webp" width="100%" alt="A green skin with squarer corners, on the Water page"></td>
<td width="33%"><img src=".github/readme/skin-3-en.webp" width="100%" alt="A cream skin with brown text, on the Music page"></td>
</tr>
</table>

Everything changes at once, and Settings has a search box and Undo.

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset=".github/readme/settings-dark-en.webp">
<img src=".github/readme/settings-light-en.webp" width="700" alt="Settings, Appearance: the search box and the sections on the left, the five styles on the right">
</picture>
</p>

<details>
<summary><b>Styles, skins, figures, gestures, size and profiles</b></summary>

- **Five styles**, from solid black to liquid glass.
- **Your own skin.** Background, text, accents, border and shape, on top of any style. Save it, export it and share it.
- **Figures your way.** Volume with `%` or only the bar, time left or total time, "5 min ago" or the exact time, shorter or fuller notices: 47 things in HUDs, notices and pages, each picked from real examples.
- **Gestures.** Choose what a right click, a middle click, a double click and the wheel do on the notch.
- **Size and place.** From 80 % to 160 %, on the display you want, with the pages you use in the order you like. Or shrink the closed notch to a thin line.
- **Ready-made profiles**: Notchi, Light, Clock only, Music and Productivity.

</details>

<details>
<summary><b>Every setting</b></summary>

| Section | What you can change |
| --- | --- |
| **General** | Start with Windows · see the welcome again |
| **Language and region** | 69 languages · region, time and date patterns, calendars, week, numbers and units |
| **Notch** | When it opens and closes · which page it opens on · gestures · hide it in full screen and in screenshots |
| **Closed notch** | Left, middle and right pieces · how most are written, with icons too · width · what changes with a song, a video or the timer · minimal · lift on hover · mascot |
| **Display** | Which display shows the notch, or follow the main one · notch on several displays (experimental) · its size |
| **Appearance** | Style, and for the glass ones their blur, transparency, edge, colour and shadow · skin editor and My skins · with Rusty Files, what it follows |
| **Pages** | Turn each page on or off and change their order |
| **Music & video** | Synced lyrics · scroll long titles · click the song to go to its app and its browser tab · a preferred player, and apps that never show |
| **Pomodoro** | Presets, your own, or phase by phase · rounds · what starts on its own |
| **Water and counters** | Daily goal and up to three sip sizes · your own counters · reminders |
| **Tasks** | What the page shows and in what order · default list · alerts ahead · how long Snooze waits |
| **Shelf** | What a click does · how much it holds · empty it |
| **Clipboard** | Keep the history after closing · how much it holds · clear it |
| **Devices** | Read wireless batteries · show them in the bar · low battery alert and its threshold |
| **Desktops** | Window titles or only icons · which displays show the page |
| **System resources** | View · which resources and in what order · how often it measures · warnings · keep measuring with the page closed |
| **Notifications and sounds** | Do not disturb and quiet hours · sound and length · which notices and displays you get |
| **Accessibility** | Reduce motion |
| **Rules and profiles** | Your rules · ready-made profiles · commands for scripts (`notchi.exe --do`) |
| **Privacy and data** | What is kept and where · export and import your settings · reset |
| **Advanced** | What's running · battery saver · every setting in one list |
| **What it shows** (inside each section) | How figures, dates and notices are written |
| **About** | Version · what's new, and whether it shows after updating · licences |

</details>

## Rules: when this happens, do that

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset=".github/readme/rules-dark-en.webp">
<img src=".github/readme/rules-light-en.webp" width="700" alt="Settings, Rules and profiles: the example rules, with the one that opens the music when the headphones connect turned on">
</picture>
</p>

Connect your headphones and the music opens; unplug the charger and Notchi saves power. You choose what sets a rule off (a time, the charger, the music, a task…) and what it does: open a page, change profile or style, send a notice, play a sound, open a file or a link. Six examples come with it, turned off.

## In your language

<p align="center"><img src=".github/readme/languages.webp" width="100%" alt="The same water reminder in Japanese, Arabic, German, Hindi, Chinese, French, Korean, Russian and Hebrew"></p>

69 languages. Most translations are automatic and nobody has reviewed them yet: [tell us](https://github.com/NiAlCa/notchi/issues) if one reads wrong.

## On several displays (experimental)

<p align="center"><img src=".github/readme/displays-en.webp" width="700" alt="Two displays, each with its own notch: one open on the music and one closed"></p>

With two or more displays connected, Settings → Display can put a notch on each one, or only on the ones you pick. It is off by default and still being tested: each extra notch uses a bit more of your PC, more with glass, and it may fail in rare cases.

## With Rusty Files' look

Installed from Rusty Files, Notchi can follow its theme, colours, material, accent, font and language, and it changes when Rusty Files does. New installs start that way; if you already used Notchi, it looks as before until you pick the **Rusty Files** style in Settings → Appearance. It needs Rusty Files 1.3.4 or later.

With HyperGlass or Acrylic, the notch wears Notchi's own glass in Rusty Files' colour: close to theirs, not identical.

## Your privacy

**Nothing leaves your PC except lyrics lookups, and only while the lyrics view is on.** Notchi never asks for administrator rights.

<details>
<summary><b>What it connects to, what it looks at and what it keeps</b></summary>

- The only connection Notchi makes is to [LRCLIB](https://lrclib.net), to ask for a song's lyrics (title, artist, album and length), and only while the lyrics view is on: then, for each new song.
- It never asks for administrator rights.
- It never records what you type. To show Caps Lock and the keyboard language it looks at each key and lets it through; with those two displays off, it doesn't look at the keyboard at all.
- The Desktops page only looks at your desktops while it is on screen, and window titles go neither to disk nor to Notchi's log.
- Your settings and data stay in `%APPDATA%\Notchi`. If they cannot be saved (full disk, read-only file…), Notchi tells you.

</details>

## Questions

<details>
<summary><b>Does it work with my music player?</b></summary>

If it shows up in Windows' own media controls (the ones above the volume in Quick Settings), yes.
</details>

<details>
<summary><b>I click the song and it doesn't go to its tab.</b></summary>

Notchi looks for a tab with the song's title in its name. If there is none, it brings the browser's window to the front and leaves the tab as it was; if two tabs have the same title, it may pick the wrong one. Tried with Edge, Chrome, Brave, Opera and Firefox. Both things can be turned off in Settings → Music & video.
</details>

<details>
<summary><b>How does it change desktops?</b></summary>

It presses Win+Ctrl+arrow for you, so you pass through the desktops in between. If Windows doesn't switch, the page says so. Tried with Rusty Files as the shell, not yet with File Explorer.
</details>

<details>
<summary><b>Why are there no temperatures?</b></summary>

Processor temperature and fan speed cannot be read without administrator rights or a driver, and Notchi uses neither.
</details>

<details>
<summary><b>Do the glass styles cost more?</b></summary>

Yes. Frosted and Liquid copy what is behind the notch and keep the graphics card awake: they use a good deal more memory and some CPU while you use the PC. Classic, Smoked and Light are the light ones.
</details>

<details>
<summary><b>Does it show in my screenshots?</b></summary>

Yes, and when you share your screen, with the glass just as you see it where Windows allows it. To keep it out, turn on **Hide in screenshots** in Settings → Appearance; it works with any style.
</details>

<details>
<summary><b>It covers something I need to click.</b></summary>

Right-click the notch to shrink it to a thin line, make it smaller in Settings → Display, or move it to another display. Only the notch itself catches the mouse; clicks around it go through.
</details>

<details>
<summary><b>A translation reads wrong.</b></summary>

Most translations are automatic and nobody has reviewed them yet. [Open an issue](https://github.com/NiAlCa/notchi/issues) with the language, the text you see and how it should read.
</details>

<details>
<summary><b>How do I remove it?</b></summary>

Rusty Files → Add-ons → Notchi → Remove. Your settings stay in `%APPDATA%\Notchi`; delete that folder if you don't want them.
</details>

Something else, or something broken? [Open an issue](https://github.com/NiAlCa/notchi/issues).

## Licence

[MIT](LICENSE). If you use any part of Notchi in your own project, you must keep its licence notice, which credits **NiAlCa** and **Notchi** and links here. In the images, the app itself drew the notch and its windows, with made-up data; the backgrounds, the displays and the pointer were added afterwards.
