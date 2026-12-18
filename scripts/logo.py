# Iruist logo: assets/logo-source.png (transparent sticker) is the source of truth.
# Run: python scripts/logo.py  -> web logo, Windows .ico, tray/window icons, Android launcher.
import os
from PIL import Image

root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
src = Image.open(os.path.join(root, 'assets', 'logo-source.png')).convert('RGBA')
src = src.crop(src.getchannel('A').getbbox())
side = max(src.size)
sq = Image.new('RGBA', (side, side), (0, 0, 0, 0))
sq.paste(src, ((side - src.width) // 2, (side - src.height) // 2))

def size(n, pad=0.0):
    """Square n x n, transparent, the mark inset by pad (fraction of n)."""
    inner = round(n * (1 - 2 * pad))
    out = Image.new('RGBA', (n, n), (0, 0, 0, 0))
    out.paste(sq.resize((inner, inner), Image.LANCZOS), ((n - inner) // 2, (n - inner) // 2))
    return out

d = os.path.join(root, 'crates', 'desktop')
size(256).save(os.path.join(d, 'web', 'logo.png'), optimize=True)
size(256).save(os.path.join(d, 'assets', 'iruist.ico'), sizes=[(16, 16), (20, 20), (24, 24), (32, 32), (40, 40), (48, 48), (64, 64), (128, 128), (256, 256)])
for n in (32, 64):
    open(os.path.join(d, 'assets', f'icon{n}.rgba'), 'wb').write(size(n).tobytes())

# Android adaptive icon: 108dp foreground, mark inside the 66dp safe zone (pad ~19%).
res = os.path.join(root, 'android', 'app', 'src', 'main', 'res')
for dpi, px in {'mdpi': 108, 'hdpi': 162, 'xhdpi': 216, 'xxhdpi': 324, 'xxxhdpi': 432}.items():
    os.makedirs(os.path.join(res, f'drawable-{dpi}'), exist_ok=True)
    size(px, pad=0.11).save(os.path.join(res, f'drawable-{dpi}', 'ic_launcher_fg.png'), optimize=True)
print('logo assets written')
