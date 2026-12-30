# Gallra

Gallra is a culling app for Nikon Z raw files (NEF), for Windows and Apple silicon Macs. It is made for
the ZR and [tested with 15 Z cameras](#supported-cameras). Browse to a folder in the tree on the left, see
its photos at once in a filmstrip beside one large photo, and rate them with the number keys. Each rating is saved as an XMP sidecar file next to its NEF. The NEF files
themselves are never changed.

Gallra has no menus, toolbar, settings screen or metadata panel. It does one job: culling. The photos
you keep go on to your editing software, and Gallra can open them in a new DaVinci Resolve project.

**Status:** works on Windows and on Apple silicon Macs. There is no app to download: you
[build it from the source](#getting-started), which takes one command.

![The main window with rated photos](docs/screenshots/main-window.png)

## Contents

- [Getting started](#getting-started)
- [Culling a folder](#culling-a-folder)
- [Keys](#keys)
- [The screen](#the-screen)
- [Moving picks](#moving-picks)
- [Exporting to DaVinci Resolve](#exporting-to-davinci-resolve)
- [Ratings and files](#ratings-and-files)
- [Which photos Gallra reads](#which-photos-gallra-reads)
- [Supported cameras](#supported-cameras)
- [Design choices](#design-choices)
- [Building from source](#building-from-source)
- [Known limits](#known-limits)
- [Patent notice](#patent-notice)
- [Credits and licences](#credits-and-licences)

## Getting started

This repository holds the source code only. Compiled apps are not offered, because of the patents on one of
Nikon's compression formats. Please read the [patent notice](#patent-notice) before you build or share
Gallra.

1. Install [Rust](https://rustup.rs), the current stable version. On Windows, also install the Visual Studio
   C++ Build Tools, which the Rust installer offers. On a Mac, run `xcode-select --install`.
2. Download this repository with the green *Code* button and unpack it, or clone it with Git.
3. Open a terminal in its folder and run:

   ```
   cargo build --release --locked
   ```

4. Start the app:
   - **Windows:** `target\release\gallra.exe`. It is a single file that you can move anywhere.
   - **Mac:** `target/release/gallra`. To get an app you can open from Finder, see
     [Making Gallra.app](#making-gallraapp).

Gallra opens maximised. It needs no setup, and it reopens the folder you used last.

## Culling a folder

1. Click a folder in the tree. A folder with NEF files opens at once, with its first photo selected.
   A folder without NEF files expands or collapses.
2. Press **1** to give the photo one star, meaning "a first selection". Each rating from 1 to 5 moves
   on to the next photo. Press **0** to remove the stars; that keeps you on the photo.
3. Press **→** or **Space** to move on without rating.
4. At the end of the folder, a short prompt says how many photos have stars and offers the next pass.
   Press **Enter**. The filter rises by one star, so only starred photos show. Give the best of them
   **2**. Two passes are usually enough.
5. When you are done, press **M**, or the *Move picks* button, to put the chosen photos in a subfolder.
   See [Moving picks](#moving-picks). Or press **E** to copy them to another place and open them in
   DaVinci Resolve. See [Exporting to DaVinci Resolve](#exporting-to-davinci-resolve).

Every rating is saved as soon as you press the key, so there is nothing to save.

## Keys

| Key | Action |
|---|---|
| 1 to 5 | Give that many stars, then go to the next photo |
| 0 | Remove the stars and stay on this photo |
| Alt + 0 to 5 | The same as the plain number keys |
| → or Space | Next photo |
| ← or Backspace | Previous photo |
| Z | Toggle 100% zoom |
| B | Toggle monochrome |
| Enter | Start the next pass, when the end-of-pass prompt is showing |
| M | Open the Move picks dialog |
| E | Open the Export to Resolve dialog (Windows and Mac) |
| F | Swap the filmstrip and the folder tree |
| Ctrl+Z (Cmd+Z on a Mac) | Undo the latest rating or move |
| Esc | Close the message or the prompt, or cancel a dialog |

Holding a number key rates one photo only. Holding → or ← keeps moving. While a dialog is open, it takes
every key: Enter presses its main button, and Esc cancels.

## The screen

Gallra has one panel on the left, and the photo fills the rest of the window.

![The folder tree](docs/screenshots/folders.png)

**The top of the panel** shows the photo's file name and position, such as `DSC_0419` and `8 of 38`.
Below them are the focal length, aperture and ISO, and the date and time, all taken from the photo's
file. Values the file does not have are left out. Next is the button for the open folder, with its
name and the `F` key. Hover over it to see the full path. The top of the panel also drags the window.

**The filmstrip** sits below. It begins with the star filter: `All 38`, `★ 12`, `★★ 4`. Each filter
means "this many stars or more", and levels above the highest rating in the folder are not shown. With
three or more levels, the filter has two rows. Then come the thumbnails in file name order. Each has its
name and its stars underneath. The selected thumbnail has a light frame, and the strip keeps it in the
middle. A **Move picks** button appears at the bottom of the panel once any photo has a star.

**The folder tree** replaces the filmstrip when you press **F** or click the folder button. Press it
again, or click the folder that is already open, to return to the photos. Windows lists every drive,
including a card when one is inserted. A Mac lists the home folder and everything in `/Volumes`. Other
systems list the home folder and `/`. Folders that hold NEF files show how many there are. A card that
is inserted or removed appears or disappears without a restart. Clicking a folder with NEF files opens
it. Clicking an arrow, or a folder with no NEF files, only expands or collapses it.

**The photo** is fitted to the space beside the panel, centred, shown upright, and never cropped.

Colours are neutral grey, so nothing tints how the photo looks. The only colour is the blue keyboard
focus outline, which appears when the keyboard moves the focus. The type is Inter.

On Windows there is no system title bar. The minimise, maximise and close buttons sit at the top right.
On a Mac the system buttons sit at the top of the panel.

### 100% zoom

Press **Z**, or click the photo, to show it at 100%: one photo pixel per physical screen pixel, sharp and
on whole pixels. Click again to return to fitting. At 100% the photo runs under the panel. Drag to move
around it. Dragging stops at the edges of the space beside the panel, so every part of the photo can be
brought into view. The zoom and the spot stay when you move to the next photo, so you can compare
sharpness across a burst.

![A photo at 100% zoom](docs/screenshots/zoom-100.png)

### Monochrome

Press **B** to see the photo in monochrome, and again for colour. Under strongly coloured stage light the
colour view can turn a face into one flat patch, because the light is outside the colours a screen can
show. The raw file often still holds the detail. The monochrome view adds up the light that the red,
green and blue photosites collected, without the white balance and colour conversion, so that detail
shows. It stays on for the next photos and folders until you press **B** again or close Gallra.
Thumbnails stay in colour.

### Look

Every photo has the same fixed look. Gallra uses the camera's white balance and lifts the mid tones with
a soft S-curve, to come close to the camera's own JPEG. Apart from the monochrome view, there are no
exposure, colour or tone controls.
The embedded JPEG is never read, not even for a thumbnail.

### Messages

Messages appear at the bottom of the panel, above the Move picks button, and push the filmstrip up. The
photo keeps its size. After a move, a message such as `Moved 4 photos to Picks.` offers **Undo**. It
goes at the next key that changes a photo or a rating, or after ten seconds, and Undo keeps working
after that. Errors stay until you close them with Esc or until the next rating succeeds.

When a pass ends, a bar floats over the photo's lower edge. It says how many photos have the next
star level, offers **Go through the 3** (Enter), **Move picks** (M), **Export to Resolve** (E, on Windows
and Mac) and **Close** (Esc).

## Moving picks

Press **M**, or the *Move picks* button, to open the dialog. It is centred in the window, and the rest of
the window is darkened behind it.

![The Move picks dialog](docs/screenshots/move-picks.png)

- **Photos to move:** the star levels in the folder, each with its count. It starts on the level of the
  active filter, or on the highest rating when the filter is *All*.
- **Subfolder name:** starts as `Picks`. A name that Windows does not allow turns the Move button off and
  says why.
- **Summary:** for example, `4 NEFs and 4 XMP files go to …\Picks. The other 34 stay where they are.`
- **Move 4** has the focus, so M then Enter is enough. Cancel, or Esc, closes the dialog.

Gallra protects your files:

- It never deletes a photo and never overwrites a file.
- Each NEF moves together with its XMP sidecar. No other file moves, including a JPEG with the same name.
- If any target name already exists in the subfolder, nothing moves, and the dialog names the clash.
- If a move fails partway, the files already moved go back, and a message says what failed.
- An existing subfolder with that name is used, not replaced.
- Moves stay inside the open folder. Moving to another drive is not supported.

After a move, the subfolder appears in the tree with its count, and the filter returns to *All*.

**Undo** (Ctrl+Z, or Cmd+Z on a Mac) moves everything back. It removes the subfolder only if Gallra
created it and it is now empty.

## Exporting to DaVinci Resolve

Press **E**, or *Export to Resolve* at the end of a pass, to start grading your picks. Gallra copies them to
a place you choose and opens them in a new Resolve project. The originals stay where they are, so this
works straight from a card. Moving picks is separate, and neither needs the other.

This needs DaVinci Resolve **Studio** 21.1.2 or newer in its usual folder, on Windows or a Mac.

**Once, before the first export:**

1. In Resolve, open *Preferences > System > General* and set *External scripting using* to *Local*.
2. If you want a grade on every photo, open the Gallery on the Color page, make a PowerGrade album called
   `Gallra`, and put your PowerGrade in it. Gallra uses the first one. Without that album, the photos are
   not graded.

**Each time:**

1. Press **E** and choose which star levels to export, as in the Move dialog. Enter goes on.
2. Choose where to copy the photos. Gallra makes a new folder there, named after the days the photos were
   taken, such as `photos 2026-12-28` or `photos 2026-12-20 to 2026-12-28`.
3. Resolve gets a new project with the same name, with the photos in an album. The album opens on the Color
   page with your grade applied.

You can go on culling while the photos are copied. The panel shows how far it is, and says if a step did
not work.

- **Your files are safe.** Each copy is compared with its original. The XMP sidecars are copied too. If a
  copy fails, Gallra removes the copies it made. Nothing is overwritten: a name that is taken gets a number,
  such as `photos 2026-12-28 (2)`.
- **Your work in Resolve is safe.** A new project closes the one that is open. So if the open project holds
  clips, bins or timelines, Gallra says so and copies nothing. Save it, choose *File > New Project*, and try
  again.
- **Resolve is closed?** Gallra starts it.
- **The grade is missing?** Resolve may not hand out a PowerGrade while its Gallery is hidden. Show the
  Gallery and export again. As a fallback, export the grade from Resolve as a `.drx` file and save it as
  `grade.drx` in [Gallra's own folder](#what-gallra-remembers).

## Ratings and files

Ratings are standard XMP, so other programs can read them.

- **Where the rating lives.** The sidecar of `DSC_0001.NEF` is `DSC_0001.xmp` in the same folder. The
  rating is the standard `xmp:Rating` value, 0 to 5. This is the naming FastRawViewer uses, so its
  ratings show up in Gallra, and Gallra's show up there.
- **Other data is kept.** Changing a rating keeps everything else in the sidecar, byte for byte.
- **Camera stars.** If a NEF has no sidecar rating, the stars set in the camera are shown. Gallra reads
  them from the XMP packet inside the NEF. Removing them in Gallra writes a `0`, so the camera's stars
  do not come back.
- **No empty files.** Removing the stars writes a `0` only when a sidecar exists, or when the camera gave
  stars. It never creates a file for nothing.
- **Safe writes.** A sidecar is written to a temporary file and then renamed into place, so a crash or a
  pulled card cannot leave a half-written file. A sidecar that is not well-formed XML is left untouched.
- **Failed saves.** If a rating cannot be saved, for example on a write-protected card, the stars return
  to their old value and a message gives the reason.
- **The NEF is never changed.** Ratings write only the sidecar. A move only renames files.

### The folder stays current

Gallra checks the open folder every two seconds. A new NEF appears once its size and time are unchanged
across two checks, so a file still being copied never shows half-written. A deleted photo leaves the
filmstrip.

### What Gallra remembers

Gallra keeps two small text files, written only when they change:

- `folder.txt` holds the folder you had open.
- `place.txt` holds, for each folder, the current photo at each star level. Returning to a folder puts
  you back where you were, including after a restart.

A `grade.drx` that you put there is the fallback grade for
[exports to Resolve](#exporting-to-davinci-resolve). Gallra only reads it.

They live in `%APPDATA%\Gallra\` on Windows, `~/Library/Application Support/Gallra/` on a Mac, and
`$XDG_CONFIG_HOME/Gallra/` (or `~/.config/Gallra/`) elsewhere. Deleting them resets Gallra to its first
start. Gallra makes no network connections.

## Which photos Gallra reads

- **Files:** `.NEF` files directly inside the open folder. Subfolders are opened from the tree. Files
  whose names start with a dot, such as the `._` files a Mac writes to memory cards, are ignored.
  Photos are listed in natural order, so `DSC_9` comes before `DSC_10`.
- **Compression modes:** lossless, lossy and uncompressed NEFs, and High Efficiency and High Efficiency★.
  Gallra picks the decoder for each file.
- **Sensor data only.** The embedded JPEG is never read, so it can never appear.
- **Unreadable files.** A NEF that cannot be read shows `Can't read DSC_0419.NEF.` in the photo area and
  `Can't read` on its thumbnail. It can still be rated, skipped and moved.
- **Wide photos.** Photos wider than 8,192 pixels open, on graphics cards that allow textures that large.
- **Unreadable folders** stay in the tree and say so when clicked.
- **Stills only.** Video is not supported.

### Supported cameras

Sample NEFs from these cameras have been opened in Gallra. For each file, the picture was compared with the
camera's own JPEG where the file has one, and the photo details with ExifTool.

| Camera | Lossless | Lossy | Uncompressed | High Efficiency | High Efficiency★ |
|---|---|---|---|---|---|
| Z 5 | ✓ | ✓ | | | |
| Z5II | ✓ | | | ✓ | ✓ |
| Z 6 | ✓ | ✓ | ✓ | | |
| Z 6II | ✓ | ✓ | ✓ | | |
| Z6III | ✓ | | | ✓ | ✓ |
| Z 7 | ✓ | ✓ | ✓ | | |
| Z 7II | ✓ | ✓ | ✓ | | |
| Z 8 | ✓ | | | ✓ | ✓ |
| Z 9 | ✓ | | | ✓ | ✓ |
| Z 30 | ✓ | | | | |
| Z 50 | ✓ | | | | |
| Z50II | ✓ | | | ✓ | ✓ |
| Z f | ✓ | | | ✓ | ✓ |
| Z fc | ✓ | | | | |
| ZR | ✓ | | | | ✓ |

An empty cell means that no sample was tested. The camera may not offer that mode. The medium and small raw
sizes were tested on the Z 6 and Z 7. The Z5IIC and Z70 are newer than Gallra's decoders. They are
not tested and may not open.

## Design choices

These choices shape the app. Each one is deliberate.

- **Culling, not editing.** There are no exposure, colour, crop or metadata controls, and nothing makes
  JPEGs. Keepers go to an editor afterwards.
- **One panel, one photo.** Folders and the filmstrip share a single panel on the left, so the photo keeps
  the whole window.
- **Star passes.** One star for a first selection, then two stars among those, and so on, with a prompt at
  the end of each pass.
- **Rating moves on.** Rating a photo advances to the next one.
- **XMP for ratings.** Ratings are standard sidecars, so they stay usable outside Gallra.
- **Picks in a subfolder.** Picks go to a subfolder, and the rest stay where they are.
- **Resolve gets copies.** Moving picks tidies the folder, and exporting starts an edit. They stay separate
  steps, and an export never changes the originals.
- **Raw data only.** The embedded JPEG never appears, not even in a thumbnail.
- **100% zoom only.** No histogram, focus peaking, comparison or other zoom levels.
- **Neutral grey interface.** Nothing tints how the photo looks.
- **One fixed look.** The rendering is close to the camera's JPEG. The only switch is monochrome, for
  judging photos under coloured light.
- **Undo lasts for the session.** The history covers ratings and moves. It is cleared when Gallra closes.
- **Moves never overwrite or delete.** Every move is checked before it starts.
- **Run with a double-click.** The Windows build is one file with the C runtime included. The Mac build
  is an app bundle. Neither needs a terminal.
- **No network access.** Gallra has no network code, which matters when handling raw files.

## Building from source

You need a current stable Rust toolchain (edition 2024).

```
cargo run
```

Decoding and rendering are far too slow without optimisation, so the dependencies are built optimised in
debug builds too.

[Getting started](#getting-started) has the release build.

### Making Gallra.app

On a Mac, run this in the repository's folder after the release build:

```
mkdir -p Gallra.app/Contents/MacOS Gallra.app/Contents/Resources
cp target/release/gallra Gallra.app/Contents/MacOS/
cp assets/Info.plist Gallra.app/Contents/
cp assets/Gallra.icns Gallra.app/Contents/Resources/
codesign -s - --force --deep Gallra.app
```

### Layout

| Module | Job |
|---|---|
| `main.rs` | Window setup, launch details, and saving the folder and place |
| `app.rs` | Ties everything together: keys, ratings, passes, moves, undo and the live folder check |
| `cull.rs` | Culling rules. Pure state with no file access |
| `decode.rs` | Opens a NEF and picks the decoder: `rawler` for lossless, `ticoraw` for High Efficiency |
| `loader.rs` | Background decoding: the current photo, the next eight, the previous three, then thumbnails |
| `render.rs`, `render.wgsl` | Turns sensor data into the screen image, with the fixed look |
| `photo.rs` | The photo area: fitting, 100% and dragging |
| `panel.rs` | The panel: the photo's details, the folder button, and either the filmstrip or the folder tree |
| `filmstrip.rs` | The filmstrip: the star filter, thumbnails, Move picks and messages |
| `theme.rs` | Colours, type, fonts and the drawn stars |
| `tree.rs` | The folder tree, read on a background thread so a slow drive never freezes the window |
| `library.rs` | Finds folders and NEF files in natural order. Writes nothing |
| `ratings.rs` | Reads and writes `xmp:Rating`, keeping everything else |
| `picks.rs` | Moves picks with their sidecars, and undoes the move |
| `export.rs` | Copies picks with their sidecars to a new, dated folder, and hands them to Resolve |
| `resolve.rs`, `resolve.lua` | Runs the steps inside DaVinci Resolve, with the script runner that ships with it |
| `overlay.rs` | The end-of-pass prompt, messages, and the Move and Export dialogs |
| `window.rs`, `window/` | The window's own buttons and resize edges, with the Windows and macOS details |

## Testing and CI

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

`tests/gpu.rs` needs a usable GPU adapter: DirectX 12 or Vulkan on Windows, Metal on a Mac, or Vulkan
through a software driver such as Mesa on Linux. It fails, rather than skips, when there is none.

On Linux, `tests/export.rs` and `tests/app.rs` run the Resolve script against a stand-in for Resolve, and
need `luajit`.

GitHub Actions (`.github/workflows/ci.yml`) runs the checks. It keeps the built apps only in a private
repository, so a public copy or fork offers no downloads:

- **Linux:** formatting, clippy and tests.
- **Windows:** tests and a release build. CI checks that `gallra.exe` imports only Windows system DLLs,
  is a GUI program, and opens a window titled `Gallra`. Artifact: `gallra-windows`.
- **macOS:** tests, a release build and the app bundle. CI checks the signature, that the binary links
  only system libraries, and that the app stays running ten seconds after it opens. Artifact:
  `gallra-macos-arm64.zip`. This job runs on pushes to `main`, on manual runs, and on pull requests
  labelled `mac`.
- **Release:** in a private repository only. When `main` has a version in `Cargo.toml` that has no release
  yet and every check passed, the built apps become its release.

## Known limits

- **Plain High Efficiency files** (not the Star variant) are not yet confirmed to open from a ZR. Those from
  six other Z cameras do.
- **Colours** are sent as sRGB. Monitor colour profiles are not used.
- **Moves** stay inside the open folder. They cannot go to another drive.
- **Export to Resolve** was tried by its author on Windows, with Resolve Studio 21.2.2, as a separate
  script. The Mac version is not yet confirmed. A Resolve in another folder than its usual one is not found.
- **DaVinci Resolve** reading of Gallra's ratings is not yet confirmed.
- **Code signing.** The build does not sign the app with a developer identity.

## Patent notice

Nikon's High Efficiency and High Efficiency★ files use JPEG XS (ISO/IEC 21122), a codec covered by patents.
[A patent pool](https://www.jpegxspool.com/) licenses them. Gallra reads these files through
[ticoraw](https://github.com/lukaj99/ticoraw#patent-notice), which publishes source code only for the same
reason.

- Neither Gallra's licence nor those of its dependencies give you a licence to the JPEG XS patents.
- That is why this repository offers source code and no compiled app.
- Whether you need a patent licence to build, use or share Gallra depends on where you are and what you do.
  Finding out is up to you.
- Lossless NEFs do not use JPEG XS, but every build of Gallra includes the High Efficiency decoder.

This is not legal advice.

## Credits and licences

Gallra is built on these projects. Thank you to their authors.

| Project | Used for | Licence |
|---|---|---|
| [rawler](https://github.com/dnglab/dnglab) (dnglab) | Decoding lossless NEF sensor data | LGPL-2.1 |
| [ticoraw](https://github.com/lukaj99/ticoraw) | Decoding High Efficiency and High Efficiency★ NEF sensor data | MIT or Apache-2.0 |
| [egui](https://github.com/emilk/egui) and [eframe](https://github.com/emilk/egui/tree/main/crates/eframe) | The interface and window | MIT or Apache-2.0 |
| [wgpu](https://github.com/gfx-rs/wgpu) | Drawing the photo on the graphics card, through eframe | MIT or Apache-2.0 |
| [quick-xml](https://github.com/tafia/quick-xml) | Reading and writing XMP sidecars | MIT |
| [anyhow](https://github.com/dtolnay/anyhow) | Error handling | MIT or Apache-2.0 |
| [winresource](https://github.com/BenjaminRi/winresource) | Icon and version information in `gallra.exe` | MIT |
| [rfd](https://github.com/PolyMeilex/rfd) | The system's folder dialog, on Windows and Mac | MIT |
| [pollster](https://github.com/zesterer/pollster) | Waiting for that dialog, and tests | MIT or Apache-2.0 |
| [tempfile](https://github.com/Stebalien/tempfile) | Tests only | MIT or Apache-2.0 |
| [Inter](https://rsms.me/inter/) by Rasmus Andersson | The interface typeface, built into the app | SIL OFL 1.1 |
| [RawDB](https://rawdb.dnglab.org) (dnglab) | Sample NEFs for the camera tests, not included here | CC0 1.0 |
| [raw.pixls.us](https://raw.pixls.us) | Sample NEFs for the screenshots, CC0 1.0 | CC0 1.0 |

The interface uses Inter, built into the binary. The egui default fonts (Ubuntu Light, Hack, Noto Emoji and
an emoji icon font) are built in too, and serve as fallbacks.

The full list of the 217 packages in the Windows and Mac apps, with their licences and the obligations
for sharing a build, is in [THIRD_PARTY.md](THIRD_PARTY.md). Licence texts are in [licenses/](licenses/).

Gallra is Copyright (C) 2026 Peter G. It is free software under the
[GNU General Public License](LICENSE), version 3 or (at your option) any later version, and comes with
no warranty. The rawler dependency is LGPL-2.1, which places conditions on any shared build. See
[THIRD_PARTY.md](THIRD_PARTY.md) before distributing a binary.
