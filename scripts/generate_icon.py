"""Render assets/app_icon.png into BMP-backed multi-size ICO and Tauri PNG icons."""

from pathlib import Path
import sys

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
SRC_PNG = ROOT / "assets" / "app_icon.png"
ASSETS_ICO = ROOT / "assets" / "app_icon.ico"
TAURI_ICONS = ROOT / "src-tauri" / "icons"

SIZES = [16, 24, 32, 48, 64, 128, 256]


def main() -> int:
    if not SRC_PNG.exists():
        print(f"Source PNG not found: {SRC_PNG}", file=sys.stderr)
        return 1

    base = Image.open(SRC_PNG).convert("RGBA")
    if base.size != (256, 256):
        base = base.resize((256, 256), Image.Resampling.LANCZOS)

    # Save classic 32-bit DIB (BMP) entries so Windows Explorer/Taskbar reads every DPI reliably
    base.save(
        ASSETS_ICO,
        format="ICO",
        sizes=[(s, s) for s in SIZES],
        bitmap_format="bmp",
    )

    TAURI_ICONS.mkdir(parents=True, exist_ok=True)
    tauri_ico = TAURI_ICONS / "icon.ico"
    base.save(
        tauri_ico,
        format="ICO",
        sizes=[(s, s) for s in SIZES],
        bitmap_format="bmp",
    )

    base.resize((32, 32), Image.Resampling.LANCZOS).save(TAURI_ICONS / "32x32.png", format="PNG")
    base.resize((128, 128), Image.Resampling.LANCZOS).save(TAURI_ICONS / "128x128.png", format="PNG")
    base.save(TAURI_ICONS / "128x128@2x.png", format="PNG")
    base.save(TAURI_ICONS / "icon.png", format="PNG")

    print(f"Generated {ASSETS_ICO} ({ASSETS_ICO.stat().st_size} bytes)")
    print(f"Generated {tauri_ico} ({tauri_ico.stat().st_size} bytes) with sizes {SIZES}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
