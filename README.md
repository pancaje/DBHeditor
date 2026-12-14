# DBHeditor

An offset-safe save editor for **Detroit: Become Human** (PC). Edit character relationships, public opinion, and Connor's software instability directly in your checkpoint `.qdsav` files before loading them in-game.

## Features

- **100% Offset-Safe Editing:** Modifies fixed-width numeric and boolean flowchart variables (`GM ...`) in-place without changing file byte length, eliminating save corruption and game crashes on load.
- **Universal Variable Scanner:** Automatically scans and lists all numeric/boolean variables in a checkpoint with instant filters for **Hank**, **Alice**, **Luther**, **North**, **Josh**, **Simon**, **Public Opinion**, and **Connor's Instability**.
- **One-Click Deviant Path:** Instantly sets Connor's software instability (`GM 0000XJaugeConnorDeviance`) to `100` so deviant dialogue choices appear.
- **Automatic Backups & Undo:** Creates a timestamped `.bak` file before every write, plus one-click **Full Backup & Restore** for your entire save folder.

---

## Download & Installation

### Option A: Download Executable (Windows — Recommended)
1. Go to the [**Releases**](https://github.com/pancaje/DBHeditor/releases) page.
2. Download `DBHeditor.exe` from the latest release.
3. Run `DBHeditor.exe` directly — it is a standalone portable executable and requires no installation or extra DLL files.
   - *Note on Windows SmartScreen:* Because the binary is unsigned, Windows may show a *"Windows protected your PC"* popup on first launch. Click **More info** $\rightarrow$ **Run anyway**.

### Option B: Build from Source (Rust / Cargo)
1. Install the Rust toolchain (`rustup`):
   ```powershell
   winget install --id Rustlang.Rustup -e
   ```
   *(Restart your terminal after installation so `cargo` is in your `PATH`.)*
2. Clone this repository and build/run the release binary:
   ```powershell
   git clone https://github.com/pancaje/DBHeditor.git
   cd DBHeditor
   cargo run --release --bin DBHEditor
   ```

---

## Step-by-Step User Guide

### 1. Prepare Your Saves (Important)
1. **Close the game** before editing any save files.
2. **Disable Steam Cloud temporarily:** In Steam, right-click *Detroit: Become Human* $\rightarrow$ **Properties** $\rightarrow$ **General** and uncheck **Keep games saves in the Steam Cloud** (otherwise Steam will overwrite your edited file on launch).
3. Launch **DBHeditor**. It automatically detects your save folder at:
   `%USERPROFILE%\Saved Games\Quantic Dream\Detroit Become Human`
4. Click **💾 Full backup** in the top-right corner once before you begin so you always have a clean rollback point.

### 2. Edit Relationships & Story Variables
1. Select the checkpoint you want to load from the left sidebar (grouped by chapter).
2. Use the filter buttons above the variable list (**Hank**, **Alice**, **Luther**, **North**, **Josh**, **Simon**, **Public**, or **Jauge**):
   - Look for flowchart gauge variables starting with `GM ...Jauge...` (French for *gauge*, used by Quantic Dream's engine).
   - Set the value to **`100`** for maximum positive relationship / support (e.g., *Friend* / *Lover* / *Supportive*), **`0`** for neutral, or **`-100`** for minimum / hostile (e.g., *Hostile* / *Hated*).
3. *(Optional)* Click **Unlock deviant option** in the top card to set Connor's software instability to `100`.
4. Click **💾 Save changes** in the top-right bar. Edited checkpoints are marked with `✎`.

### 3. Load & Carry Progress Forward
1. Start *Detroit: Become Human* and select **Chapters** (or **Continue**).
2. If launching from the chapter menu, choose **Save** (not *Don't Save*) and play until the end of the chapter so the game writes your updated relationship values into subsequent chapters.
3. Once you are done editing and the game has saved normally, you can re-enable **Steam Cloud** (choose **Local Files** if Steam asks about a file conflict).

---

## Troubleshooting & Undo

- **Undo a single checkpoint:** Select the checkpoint and click **↺ Undo last save** to restore its previous `.bak` file.
- **Restore everything:** Click **↩ Restore backup…** in the top bar to roll your entire save folder back to any full backup snapshot.
- **Game doesn't reflect the change:** Make sure you edited the `GM ...` flowchart variable (rather than a temporary scene variable) and loaded the exact checkpoint file you modified.

---

## How It Works

Quantic Dream `.qdsav` files consist of a 4-byte little-endian uncompressed size header followed by a `zlib`-compressed object graph. Internal references rely on absolute byte offsets, so changing string lengths breaks the file. `DBHeditor` locates the serialization tag (`2b 09 22 90`) preceding fixed-width scalars (`0x2f` bool, `0x5f` int32, `0x7f` float32) and overwrites values in-place without shifting a single byte.

## Credits

Originally forked from [BouncingElf10/DBHEditor](https://github.com/BouncingElf10/DBHEditor) and refactored for offset-safe universal scalar editing.