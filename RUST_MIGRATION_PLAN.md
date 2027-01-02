# ZOFIO: Flutter to Rust migration plan

Status: the offline app (Phases 1 to 5) and YouTube Music (Phase 7) are built in `rust/` on the `rust-rewrite` branch. GitHub builds it for Android, macOS, Windows and Linux. The iPhone version comes later. Based on commit `2ce01ce` (v2.0.0+36499), read on 2026-12-29.

## 1. Summary

- **What we have:** about 5,650 lines of Dart. It ships as an Android APK and has shipped once as a macOS DMG.
- **Target:** one Rust app for Android (APK), macOS (DMG), iPhone (IPA), Windows (EXE) and Linux. Rust holds all app logic, the audio engine and the UI. Android keeps a small Kotlin layer and iPhone a small Swift one, because media controls and access to the phone's songs are only offered through those systems' own APIs.
- **Chosen stack:** Tauri 2 (app shell) + Leptos (UI in Rust, compiled to WASM) + our own audio engine on Symphonia and cpal.
- **Order:** the core, then macOS, then Windows and Linux, then Android, then iPhone, then online features. The Flutter app stays releasable until the Rust app matches it.
- **Biggest risks:** Android background playback (not tested yet), and YouTube streaming (tested: direct streaming fails, see Phase 0).

## 2. What the app does today

| Area | Current behaviour | Source |
|---|---|---|
| Start-up | Choose online or offline mode; online requires login | `main.dart`, `mode_selection_screen.dart` |
| Library | Android: MediaStore + app documents + `Music/Zofio`. macOS: scans `~/Music` + chosen folders | `audio_provider.dart` |
| Browsing | Home, Songs (search, A-Z bar), Library (artists, albums), Folders, Favorites | `widgets/`, `screens/` |
| Playback | Queue, seek, next/previous, shuffle, background playback, media notification | `audio_provider.dart` |
| Effects | Speed and pitch, 0.5x to 2.0x | `equalizer_screen.dart` |
| Online | YouTube search, quick picks, hits, streaming via a local proxy, downloads | `youtube_service.dart` |
| Account | Google sign-in through Firebase Auth | `auth_provider.dart` |
| Settings | Accent colour, font scale, minimum duration, ignored paths, library folders | `settings_provider.dart` |
| Updates | Forced update dialog from GitHub Releases | `update_service.dart` |

**Platforms.** Android and macOS are the real targets. Windows and Linux folders exist, but the library code calls an Android/iOS plugin there and no audio backend for them is declared, so they are scaffolding. iOS is configured but has no published release.

### Things that look finished but are not

These need a decision (build, or drop), not a port:

- "Equalizer" has no frequency bands, only speed and pitch.
- Lyrics is a placeholder page. The lyrics, auto-play and output-quality settings are saved but never read by playback.
- Tapping an artist does nothing (`artist_list.dart:72`).
- The waveform is random bars, not the song's audio.
- "Full Player UI" and "Misc" settings do nothing.

### Bugs to fix in the rewrite, not copy

Found by reading the code; not reproduced on a device.

1. **Forced update never fires for the current tag format.** The tag `v2.0.0+36499` yields the part `0+36499`, `int.parse` throws, and the error is swallowed (`update_service.dart:50`).
2. **Changing a setting while streaming replaces the stream.** Any settings or login change calls `filterSongs("")`, which clears the stream and loads the local playlist (`audio_provider.dart:121`).
3. **Downloads can overwrite each other.** Title clean-up removes all non-ASCII letters, so two Bangla or Arabic titles by one artist get the same filename. The artist is not cleaned, so `AC/DC` breaks the path (`audio_provider.dart:700`).
4. **"Download complete!" appears even when the download failed**, because errors are caught inside the provider.
5. **Scanned files have no duration, artist or album.** Setting a minimum duration therefore hides every song on macOS, and downloads outside MediaStore on Android.
6. **Searching on Home rewrites the global queue**, and the filter stays active in other tabs.
7. **Favoriting an online song never shows in Favorites**, since that list only looks at local songs.
8. **macOS release streaming probably fails.** The proxy needs the `network.server` entitlement, which only the debug build has.
9. **macOS library folders are probably lost on restart**: the app is sandboxed and saves no security-scoped bookmarks.
10. About shows version 1.0.0, and the only test is Flutter's counter template.

## 3. Stack decision

| | Tauri 2 + Leptos (**chosen**) | Dioxus 0.7 | Slint 1.19 |
|---|---|---|---|
| UI language | Rust (WASM) + CSS | Rust + CSS | Slint markup + Rust |
| Drawn by | System WebView | System WebView | Native renderer |
| Glass/blur look | CSS `backdrop-filter` | CSS `backdrop-filter` | Not confirmed; may need a redesign |
| Kotlin integration | Documented plugin system | JNI; I found less documentation | Manual JNI |
| Licence | MIT/Apache | MIT/Apache | GPL, royalty-free with attribution, or paid |

**Why Tauri + Leptos.** The hardest part of this app is Android integration, and Tauri documents a direct route between Rust and Kotlin. CSS also reproduces the current look closely.

**What it costs.** The UI runs in a WebView, and UI and backend communicate by messages. If "no WebView at all" matters more than the current look, choose Slint. The core crates below do not depend on the UI, so changing later costs only the UI layer.

**Alternative considered:** keep the Flutter UI and move only the logic to Rust with `flutter_rust_bridge`. Less work and less risk, but not a full conversion.

## 4. Architecture

```
rust/
  crates/
    zofio-core/      models, queue, settings, favorites, search, update check (no I/O)
    zofio-audio/     decode, speed/pitch, output, player state machine
    zofio-library/   file scan, tags, artwork, SQLite index
    zofio-cli/       command-line player for trying the engine
    zofio-online/    YouTube search, streams, downloads, Firebase auth
  plugins/
    tauri-plugin-zofio-mobile/    Kotlin and Swift: media controls, the phone's songs, sign-in
  app/
    src-tauri/       commands, events, wiring
    ui/              Leptos screens and components
```

Rules that prevent today's bugs:

- **The player owns the queue.** Screens filter their own view and never change what is playing.
- **One `Track` type** with an explicit source, `File`, `MediaStore` or `Online`, replaces checking for an `artwork_url` key.
- **Errors reach the UI** as typed results, not debug prints.
- **State changes are events:** the backend sends `player`, `library` and `download` updates. Position is sent a few times a second and the UI interpolates.

### Replacements

| Flutter package | Rust replacement | Note |
|---|---|---|
| `just_audio` | `symphonia` + `cpal`, and `ropus` for Opus | Symphonia opens Opus files but cannot decode them |
| speed/pitch | `signalsmith-stretch` | Wraps a C++ library |
| `just_audio_background` | Kotlin media service; `souvlaki` on desktop | |
| `on_audio_query` | Kotlin MediaStore query; `lofty` + folder scan on desktop | `lofty` supplies the missing tags and durations |
| `shared_preferences` | `rusqlite` | Settings, favorites and library index |
| `youtube_explode_dart` | YouTube's embedded player | `rustypipe` failed the Phase 0 test; see decision 2 |
| local HTTP proxy | removed | Not needed either way |
| `firebase_auth`, `google_sign_in` | Firebase REST + `oauth2` (desktop) or Credential Manager (Android) | Tokens in system secure storage |
| `dio`, `http` | `reqwest` | |
| `provider` | Leptos signals | |
| `file_picker`, `url_launcher` | Tauri dialog and opener plugins | |

## 5. Phases

Each phase ends with something runnable and a clear pass condition. Sizes (S/M/L) are relative.

### Phase 0: Prove the risky parts (S) - decision gate

Throwaway prototypes:

- **Android playback:** play an MP3 with the Rust engine, screen off, for 30 minutes on a real phone, with notification controls, and with the app swiped away.
- **YouTube:** resolve and play 20 varied videos from a phone and a Mac, and seek within them.
- **Look:** the player screen with blur and glow at a smooth frame rate on a mid-range phone.
- **Upgrade:** install a test build over the current APK with the same app ID and signing key.

**If one fails:** use ExoPlayer behind the same player trait; ship offline first; simplify effects or reconsider Slint; or plan a one-time reinstall, in that order.

#### YouTube result (2026-12-29, Mac only): direct streaming fails

The same 20 videos (pop, Bangla, Hindi, Arabic, Japanese, classical, 1-hour mixes, new releases), tested from one Mac and one network. Pass means it starts, seeks to the middle and keeps playing.

| Method | Passed |
|---|---|
| Search with `rustypipe` 0.11.4 | 20/20 |
| Direct audio with `rustypipe`, iOS client | **1/20** |
| Direct audio with `rustypipe`, its TV, Android, mobile and desktop clients | **0/20** each |
| YouTube's official embedded player, in a browser | **19/20** (one owner blocks embedding) |

- **iOS client:** YouTube sends the first 1 MB, about a minute, then answers 403. Requesting the bytes in four different ways gave the same cutoff, so the test method is not the cause.
- **Other clients:** `rustypipe` can no longer read YouTube's current player code. Its last player fix was in April 2025, and the unreleased commits since do not touch this.
- **Decoding is fine:** for the one video that streamed fully, Symphonia played and seeked its AAC audio in under half a second.
- **Not pursued:** generating the tokens YouTube asks for means running its bot check on the app's behalf. That defeats a protection, and breaks whenever YouTube changes it.
- **Not tested:** phones, sound through speakers, the embedded player inside Tauri, or whether today's Flutter app still streams.

### Phase 1: Core (M) - built 2026-12-29

Workspace, CI (fmt, clippy, tests), `zofio-core`, SQLite schema.

**Done when:** queue, shuffle, filters, favorites, filename clean-up and version comparison have passing tests, including bugs 1, 2, 3 and 6.

Built before Phase 0 because it does not depend on those results. Choices made here:

- Tests also cover bugs 5 and 7. All of these fixes reach users only once later phases use the core.
- Tags must have three numbers. The old `v1` and `v8` tags are rejected, since `v8` would read as 8.0.0.
- A higher `+build` number counts as a newer version.
- Search also matches albums. Titles that do not start with A-Z are listed last, under `#`.
- Auto-play, lyrics and output quality are not stored until they do something.
- Grouping by artist and album moves to Phase 3.


### Phase 2: Audio and library on macOS (L) - built 2026-12-30

Player state machine, speed/pitch, scan, tags, artwork cache.

**Done when:** a command-line player handles MP3, M4A/AAC, FLAC, OGG and WAV with correct seek and gap-free next, and rescans process only changed files.

| Checked | Result |
|---|---|
| Decoding and seeking, against a known tone | Exact position and length in MP3, M4A, FLAC, OGG, Opus and WAV |
| Joining two tracks | No gap or overlap, also when converted to 48 or 96 kHz |
| Speed and pitch, 0.5x to 2x | Right length, right note, position stays in step |
| Lost sound device, damaged or missing files, pausing, shuffle | Tested with a simulated device |
| This Mac's real sound device, at volume 0 | Position followed the clock; about 1% CPU and 19 MB |
| Scanning 5,000 very small songs | 0.8 s; 0.09 s when nothing changed |

Not checked: how it sounds to a listener, real music files, and unplugging real headphones.

To try it, from `rust/`: `cargo run --release -p zofio-cli -- play <file or folder>`.

Choices made here:

- **Media keys move to Phase 3**, because macOS delivers them through the app's main loop.
- A track that breaks off or cannot be opened is skipped and reported, never skipped silently.
- Songs on an unplugged drive or in an unreadable folder stay in the library.
- At the end of the queue the player pauses at the start of the last song.
- "Previous" skips a broken song backwards, not forwards again.

Known limits:

- **HE-AAC** (common in low-bitrate M4A and radio recordings) plays without its highest frequencies.
- An **M4A that was cut short**, such as a broken download, does not play. A cut MP3 or FLAC plays up to the cut.
- **`.webm`** files are not listed. `.opus` files were added in Phase 5.

### Phase 3: UI and offline macOS app (L) - built 2026-12-30

Shell, theme, Home, Songs, Library, Folders, Favorites, Settings, speed and pitch, the small and the full player, media keys.

**Done when:** every offline feature in section 2 works in a signed macOS build, and library folders survive a restart.

| Checked | Result |
|---|---|
| Every screen with 600 made-up songs, in a browser | Works at phone size, phone held sideways and desktop size |
| The real Mac app, operated by a test script, with silent songs | Playing, seeking, pausing, moving on by itself, shuffle, speed, covers and favorites work; favorites and settings survive a restart |
| DMG | 5.9 MB; built for Apple silicon only |

Not checked: media keys and the Now Playing panel (built, never pressed), choosing a folder in the Mac's own dialog, real music, large real libraries.

To build it, from `rust/app/src-tauri/`: `cargo tauri build --bundles app,dmg`. The files appear in `rust/target/release/bundle/`.

Choices made here:

- Below 800 px wide, the main pages are tabs at the bottom. Above that, they are in a sidebar.
- Artists and albums now open their own pages. Settings that did nothing are left out until they work.
- The app has its own ID for now, `com.sifat.dev.zofio`, so that it can be installed next to the Flutter app.
- The icon is `assets/images/appIcon.png` on a white tile. The original is only 360 px wide, so it looks soft at large sizes; a drawing (SVG) or a 1024 px version would fix that.

Still open:

- The Mac app is signed locally, not by an Apple developer account. Another Mac blocks it until the owner allows it under System Settings > Privacy & Security.
- Choosing folders is not available on phones. Android lists the phone's music itself (Phase 5); iPhones need their own way (Phase 6).

### Phase 4: Windows and Linux (M)

The Mac app's code, built and tried on both systems: installer (EXE), `.deb` and AppImage, media keys, sound output, and the look in each system's WebView. GitHub's build servers can make the files, so no Windows or Linux computer is needed to build, only to try them.

**Done when:** both installers work on a clean machine, and the offline features pass the same checks as on the Mac.

Built on GitHub on 2026-12-30 by `.github/workflows/rust-packages.yml`, for 64-bit Intel and AMD computers. All tests pass there on Windows and Linux too, but **nobody has started the app on either system yet**.

| File | Size |
|---|---|
| Windows installer (`.exe`) | 4.1 MB |
| Linux `.deb` | 8.0 MB |
| Linux AppImage, which brings its own web view | 82 MB |

The Windows installer is not signed, so Windows warns before running it.

### Phase 5: Android, offline (L) - in progress

Kotlin plugin: media service, audio focus, headset and Bluetooth buttons, pause on unplug, MediaStore, permissions. Phone layout and back button. Import of old settings.

**Done when:** it passes the checklist on Android 10, 13 and the current version, and upgrading from v2.0.0 keeps favorites and settings.

What there is, in a 15 MB APK for 64-bit ARM phones:

- `rust/plugins/tauri-plugin-zofio-mobile`: background playback, notification and lock-screen controls, headset buttons, pausing for calls and unplugged headphones, the list of the phone's songs, and the question for permission to see them.
- `rust/app/src-tauri/gen/android`: the Android project, made by Tauri and then adapted: dark from the start, ZOFIO's icon.
- The Back button closes the player, then goes back page by page, clears a search, goes to Home, then leaves the app while music plays on.
- **Opus**, because most music on the first test phone was `.opus`.

Tried on 2026-12-30 on one phone with Android 17, with the volume at 0:

| Checked | Result |
|---|---|
| Starting | 0.4 s; the layout stays clear of the status bar and the gesture bar |
| Finding songs | All 123 on the phone, with the covers they have; new files appear by themselves |
| Playing Opus with the screen off, 20 s | Moves on to the next song by itself; about 7% of one processor core |
| Play, pause, next and previous from the lock screen | Work |
| Jumping within a song, by tapping and by dragging | Work |
| A real phone call | Pauses, and goes on from the same second afterwards |
| Back button, leaving the app and returning | Work; music plays on |
| Killing the app and starting it again | Favorites and settings are kept. Speed goes back to normal, as in the Flutter app |
| Removing the app from the recent apps, while paused | Playback, notification and process are gone |

| Opus decoder compared with Apple's, on a Mac | Result |
|---|---|
| 10 recordings, from 8 kbit/s speech to 160 kbit/s stereo | Speech up to 16 kbit/s is identical; the rest differs by at most 0.25% of full volume |
| Speed | 150 times real time or more |
| 200,000 damaged packets | No crash |

Not checked yet: 30 minutes of playback with the screen off (the owner will try this), the notification's own buttons and position bar, unplugging headphones, and Android 8 to 16.

To build it, from `rust/app/src-tauri/`: `cargo tauri android build --apk --target aarch64`. It needs JDK 17, the Android SDK and NDK (no Android Studio), with `JAVA_HOME`, `ANDROID_HOME` and `NDK_HOME` set.

Choices made here:

- **Android 8 or newer**, because the sound system the player uses (AAudio) begins there.
- Test APKs are signed with a key that differs on every computer. To replace one by an APK from elsewhere, uninstall it first.
- Swiping the app away stops the music. After 10 minutes on pause the notification goes away.

Still open: the rest of the checklist, the import of old settings and favorites, and signing with ZOFIO's own key.

### Phase 6: iPhone, offline (L)

Swift part of the plugin: background audio, lock-screen controls, interruptions such as calls, and unplugged headphones. iPhone apps cannot search the phone for music files: songs are added through the Files app, or copied into ZOFIO's folder.

An IPA must be signed with an Apple developer account to run on an iPhone. A free account works for the owner's own phone for 7 days at a time; TestFlight and the App Store need the paid programme.

**Done when:** it plays for 30 minutes with the screen locked, with working lock-screen controls, on a real iPhone.

### Phase 7: YouTube Music (L) - works on a Mac and on a phone

The main feature since 2026-12-30: Home and Search show YouTube Music; songs on the device are in the Library.

- **Finding songs** (`zofio-online`): popular songs, mixes, languages and moods, search, and similar songs that follow by themselves. Only official songs are shown; music videos can be searched for when that is turned on in the settings, and other videos never appear. It asks what the YouTube Music website asks, without an account. There is no official way to do this: Google's own search allows [100 searches a day](https://developers.google.com/youtube/v3/determine_quota_cost), shared by all users. When YouTube changes its answers, `cargo run -p zofio-online --example ask` shows what is no longer understood.
- **Playing songs** (`player_page.rs`, `player.js`): YouTube's own embedded player in a page of its own, so that YouTube's script cannot reach the app's commands. For official songs it shows the album cover and nothing else, so it stands exactly where the cover belongs. YouTube turns down pages without a web address, so desktop apps serve this page at `localhost`, and Android at `player.localhost`.
- **[YouTube's rules](https://developers.google.com/youtube/terms/developer-policies):** the player stays visible on every page, at least 200x200 px, with nothing in front of it. Online songs pause when the app leaves the phone's screen, and cannot be downloaded.

| Check (2026-12-30) | Result |
|---|---|
| 20 songs and 20 videos (Bangla, Hindi, Arabic, Japanese, English, classical, a live stream) in a page at `localhost` | 40 of 40 play, in about a second each |
| The same in a page at `127.0.0.1`, or straight in the app's window | Turned down (errors 150 and 153) |
| Packaged Mac app: search, play, seek, pause, next, moving on by itself, favorites | Works, also in Low Power Mode |
| A song that YouTube does not play | Skipped, with a message |
| No connection to YouTube | Says so; "Play" tries again |
| Android 17 phone: search, play, pause, seek, next, moving on by itself, Back button | Works; a song starts within 5 seconds |
| Leaving the app on the phone, and coming back | The sound stops within 1.5 seconds; "Play" goes on from the same place |
| Changing between online songs and songs on the device | Works both ways, on the phone and on the Mac |

**Not checked yet:** Windows, Linux, older Android versions, turning the phone's screen off during an online song, and sound (all tests were muted).

**Left out:** lyrics, and the notification for online songs.

**Before a release:** YouTube asks apps to [identify themselves](https://developers.google.com/youtube/terms/required-minimum-functionality) with an address made from the app's ID. The page passes that ID along, but its own address is `localhost`.

### Phase 7b: Session and new design - built 2027-01-02

**The app goes on where it was.** What plays, the whole queue and the place in the song are saved while music plays (`keeper.rs`, table `session`). Closing the app, swiping it away on the phone, or a crash leaves the song paused; the next start shows it again, for songs on the device and from YouTube Music.

**New design, "Sleeve".** Several designs were drawn with real songs and compared in a browser; this one was chosen.

- The colors of the whole app come from the cover of the current song (`color.rs`). This can be turned off.
- One cover (`stage.rs`) glides between the small and the large player. It is also the place of YouTube's player.
- The line in the player waves while music plays and is calm while it is paused. Popular songs turn like sleeves in a crate.
- Swipe the small player left or right for the next or previous song and up for the large one; pull the large one or a sheet down to close it.
- Also new: playlists, "Played lately", the queue with "Play next", repeat, and a sleep timer.
- Nothing moves if the system asks for less motion.

| Check (2027-01-02) | Result |
|---|---|
| Every screen in a browser, at phone and desktop size, with 150% text, without internet, without songs, and while loading | Works |
| Scrolling, opening pages and the player, with 5000 songs on the device | 60 pictures a second; the slowest took 34 ms |
| Mac app: a YouTube song, app closed and opened again | Paused at the same place; "Play" goes on from there |
| Mac app: a song on the device, app killed without warning | The song and the place, at most 10 seconds old, were saved |
| Music videos turned off | The app asks YouTube for songs only |

| Android 17 phone: installed over the previous version | Starts in 0.2 seconds; the songs on the device are still listed |
| Phone: a YouTube song, app closed and opened again | Paused at the same place; "Play" goes on from there |
| Phone: a song on the device, playing in the background, app closed and opened again | Kept playing in the background; paused at the same place after closing |
| Phone: changing pages, opening the player, scrolling 123 songs | 1 to 2% of the pictures came late |

**Not checked yet:** Windows, Linux, older Android versions, and sound (all tests were muted).

**Ads:** YouTube decides whether its player shows one. YouTube's terms do not allow apps to remove them, so this app does not. Songs on the device never have any.

### Phase 7c: For you, playlists, Google login and radio - built 2027-01-02

- **"For you"** on Home (`taste.rs`): songs similar to what is played and liked in ZOFIO. No login. Kept for a day; a button asks for others.
- **Playlists by link:** a public or unlisted YouTube playlist is saved with its link and can be refreshed. Most of them hold videos, so each one is looked up on YouTube Music (`matching.rs`) and its song is used. What has no song there is left out, and the page says how many. YouTube refuses more searches after a few hundred in a short time, also those that the user types. So at most 150 new videos are looked up in one go, two at a time, and the app stops at the first refusal. Updating the playlist later goes on from there.
- **Google login (optional):** the user's own playlists, private ones too, and liked music. Read-only. Computers log in through the browser, Android through Google Play services. Each user registers the app once: [rust/GOOGLE_LOGIN.md](rust/GOOGLE_LOGIN.md). What Google sends is deleted on logging out, and after 30 days at the latest.
- **Radio** (`live.rs`, `zofio-online/radio.rs`): free internet stations from the [Radio Browser](https://www.radio-browser.info) directory. The app's own engine plays them, so they go on in the background and have buttons on the lock screen.

Google does not tell apps which playlists the user saved from others, or what YouTube recommends. The link and "For you" stand in for these.

| Check (2027-01-02) | Result |
|---|---|
| Playlist with 71 entries, by link | 35 songs, 14 left out, in 12 seconds |
| Playlist with 40 entries, by link | 23 songs, 17 left out, in 5 seconds |
| 8 Bangla and Hindi stations with the real sound engine, muted | All play, after 0.5 to 2.5 seconds; pausing and going on works |
| Every new screen in a browser, at phone and desktop size | Works |
| Mac app: "For you", 4 stations, next and pause, a playlist by link, data from the previous version | Works |
| Android 17 phone: updated over the previous version | The paused song was kept; "For you" and the stations appear |
| Phone: radio with the app minimized; next, pause and play from outside the app | Works |
| Phone: radio with the screen off and locked | 45 seconds of sound in 46 seconds, no gaps |
| Phone: a YouTube song from "For you" | Plays; pauses when the app is minimized |
| Phone: a playlist by link | Not finished: YouTube refused the searches, after hundreds of them in the tests of that day |
| Google login | Only against a stand-in for Google's servers |

**Not checked yet:** the login with a real Google account, a playlist by link on a phone, and the gentler lookups with a real playlist.

### Phase 8: Release and cutover (M)

The existing `main.yml` builds and publishes a Flutter release on every push to `main`, so change it before merging Rust work there. CI builds all five versions; beta beside the Flutter version; then release and remove the Flutter code in one commit.

**Done when:** the beta has no open crash or data-loss bug, and feature parity is signed off.

**Later, each its own project:** real multi-band equalizer, lyrics, real waveforms.

## 6. Keeping existing users' data

- **App identity:** keep the Android ID `com.sifat.dev.sifat_audio.sifat_audio`, the same keystore, and a version code above 36499. Otherwise users must uninstall and lose data. macOS uses a different ID, `com.sifat.dev.sifataudio.sifatAudio`, so the build needs per-platform identifiers. Phase 0 checks that Tauri accepts both.
- **Settings:** import once from Flutter's `FlutterSharedPreferences` file (keys start with `flutter.`; lists and decimals are specially encoded).
- **Favorites on Android:** stored as MediaStore IDs, so they can be matched to songs.
- **Favorites on macOS and for downloads:** stored as Dart path hashes. They can only be recovered by reimplementing that hash, so treat them as best effort.
- **Login:** users sign in again once.
- **Old update checker:** because of bug 1, v2.0.0 users are not prompted if the new tag has a `+build` suffix. Tag the Rust release plainly, e.g. `v3.0.0`, and the old app will prompt them.

## 7. Risks

| Risk | Impact | Response |
|---|---|---|
| Android stops playback in background | High | Phase 0 test; ExoPlayer fallback |
| YouTube blocks direct streams | **Happened** | Direct streaming dropped for YouTube's own player; offline never depends on it |
| YouTube Music changes its answers | Medium: no search until an update | Reading them is in one file, and leaves out what it does not know |
| YouTube's terms restrict unofficial streaming and downloading | High for store release | Already true today; Google Play may reject it. Keep online features separable |
| Opus not decoded by Symphonia | **Solved** | `ropus`, a Rust version of the original decoder. `.webm` files are still left out |
| HE-AAC songs lose their highest frequencies | Medium | Compare with the phone's own decoder in Phase 5 |
| The speed/pitch library is C++ and must be built for Android | Medium | Try it as part of the Phase 0 Android test |
| WebView performance on cheap phones | Medium | Virtualised lists; reduced-effects option |

## 8. Machine setup

Checked on this Mac: Rust 1.101.0 is installed. Flutter and full Xcode are not, and no Android SDK was found in the default location. 181 GB is free.

| For | Needed |
|---|---|
| Phases 1-3 | Rust via rustup, `wasm32-unknown-unknown` target, Trunk, Tauri CLI. The installed Command Line Tools are enough |
| Phase 0 (Android) and Phase 5 | Android Studio, SDK, NDK, Android Rust targets, a real phone |
| Phase 4 | A push to GitHub to build there; a Windows and a Linux computer, or virtual machines, to try the result |
| Phase 6 | Full Xcode, CocoaPods, an Apple developer account, a real iPhone |
| Comparing with the old app | Flutter, or the published APK |

## 9. Decisions

1. **UI stack:** decided on 2026-12-29: Tauri 2 + Leptos.
2. **Online music:** decided on 2026-12-29: offline first, then YouTube through its embedded player. This gives up background play and downloads for online songs. Since 2026-12-30, YouTube Music is the main feature, and the iPhone version comes later.

   On 2027-01-02: songs only, with music videos as a setting that is off at first. No paid services. Later the same day: a Google login that stays optional, and free radio for listening in the background. YouTube songs still pause when the app leaves the phone's screen, and the app does not touch YouTube's ads.

   Without `rustypipe`, the app no longer has to be GPL-3.0, so the licence is a free choice.
3. **Platforms:** decided on 2026-12-30: Android (APK), macOS (DMG), iPhone (IPA), Windows (EXE) and Linux. Screens are designed for phones first and adapt to desktop windows. macOS comes first because it can be tested on this machine.
4. **Unfinished features (working assumption):** parity first, hiding settings that do nothing until they work.

## References

- [Tauri mobile plugins](https://v2.tauri.app/develop/plugins/develop-mobile/), [prerequisites](https://v2.tauri.app/start/prerequisites/), [Leptos guide](https://v2.tauri.app/start/frontend/leptos/)
- [Android background playback](https://developer.android.com/media/media3/session/background-playback)
- [Google loopback sign-in changes](https://developers.google.com/identity/protocols/oauth2/resources/loopback-migration): not allowed on Android, still fine on desktop
- [yt-dlp PO Token guide](https://github.com/yt-dlp/yt-dlp/wiki/PO-Token-Guide): why YouTube streams return 403
- [Slint licence](https://github.com/slint-ui/slint/blob/master/LICENSE.md)
