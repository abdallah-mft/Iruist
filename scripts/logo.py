# Iruist logo source of truth. Run: python scripts/logo.py
# Generates the Iruist mark (phone -> Wi-Fi -> monitor) for web, Windows and Android.
import math, sys
NAVY, LAV, GOLD, CREAM = '#0B0F1D', '#CFCAFF', '#FAE3AE', '#FBF3E4'

def rrect(x, y, w, h, r):
    return (f'M{x+r:.2f},{y:.2f}H{x+w-r:.2f}A{r},{r} 0 0 1 {x+w:.2f},{y+r:.2f}V{y+h-r:.2f}'
            f'A{r},{r} 0 0 1 {x+w-r:.2f},{y+h:.2f}H{x+r:.2f}A{r},{r} 0 0 1 {x:.2f},{y+h-r:.2f}'
            f'V{y+r:.2f}A{r},{r} 0 0 1 {x+r:.2f},{y:.2f}Z')

def rot(path_pts, a, cx, cy):
    pass

# geometry in a 64 box
dy = 1.5
phone = rrect(6.5, 19.5 + dy, 12.5, 21.5, 3.4); phone_rot = (-12, 12.75, 30.25 + dy)
cx, cy = 30.5, 37.2 + dy
def arc(r, ang=36):
    a = math.radians(ang); dx, dyy = r * math.sin(math.radians(90 - ang)), r * math.cos(math.radians(90 - ang))
    return f'M{cx-dx:.2f},{cy-dyy:.2f}A{r},{r} 0 0 1 {cx+dx:.2f},{cy-dyy:.2f}'
arcs = [arc(9.5), arc(5.6)]
dot = (cx, cy + 0.2, 1.95)
mon = rrect(41, 21 + dy, 17, 13.5, 2.4)
stand = f'M49.5,{34.5+dy}V{39.6+dy}M45.2,{40.6+dy}H53.8'
gold = (11.4, 24.6 + dy, 1.9)  # phone camera (before rotation)
SW = 3.3

def svg():
    shapes = (f'<g transform="rotate({phone_rot[0]} {phone_rot[1]} {phone_rot[2]})"><path d="{phone}"/></g>'
              + ''.join(f'<path d="{a}" fill="none"/>' for a in arcs)
              + f'<path d="{mon}"/><path d="{stand}" fill="none"/>')
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
  <rect x="1" y="1" width="62" height="62" rx="15" fill="{CREAM}"/>
  <g stroke-linecap="round" stroke-linejoin="round" stroke-width="{SW}" transform="translate(32 32) scale(0.9) translate(-32 -32)">
    <g transform="translate(1.5 1.6)" stroke="{LAV}" fill="{LAV}">{shapes}<circle cx="{dot[0]}" cy="{dot[1]}" r="{dot[2]}" stroke="none"/></g>
    <g stroke="{NAVY}" fill="{CREAM}">{shapes}<circle cx="{dot[0]}" cy="{dot[1]}" r="{dot[2]}" fill="{NAVY}" stroke="none"/></g>
    <g transform="rotate({phone_rot[0]} {phone_rot[1]} {phone_rot[2]})"><circle cx="{gold[0]}" cy="{gold[1]}" r="{gold[2]}" fill="{GOLD}" stroke="{NAVY}" stroke-width="1.5"/></g>
  </g>
</svg>
'''

def circ(x, y, r):
    return f'M{x-r:.2f},{y:.2f}a{r},{r} 0 1 1 {2*r:.2f},0a{r},{r} 0 1 1 {-2*r:.2f},0Z'

def android_fg():
    # 108dp canvas, keep the mark inside the 66dp safe circle: scale 64 -> ~70 then center.
    k = 1.0; off = (108 - 64 * k) / 2
    def layer(color, fill, tx, ty):
        p = [f'<group android:translateX="{tx}" android:translateY="{ty}">',
             f'<group android:rotation="{phone_rot[0]}" android:pivotX="{phone_rot[1]}" android:pivotY="{phone_rot[2]}">',
             f'<path android:pathData="{phone}" android:strokeColor="{color}" android:strokeWidth="{SW}" android:fillColor="{fill}" android:strokeLineJoin="round"/>',
             '</group>']
        for a in arcs:
            p.append(f'<path android:pathData="{a}" android:strokeColor="{color}" android:strokeWidth="{SW}" android:strokeLineCap="round"/>')
        p.append(f'<path android:pathData="{mon}" android:strokeColor="{color}" android:strokeWidth="{SW}" android:fillColor="{fill}" android:strokeLineJoin="round"/>')
        p.append(f'<path android:pathData="{stand}" android:strokeColor="{color}" android:strokeWidth="{SW}" android:strokeLineCap="round"/>')
        p.append(f'<path android:pathData="{circ(*dot)}" android:fillColor="{color}"/>')
        p.append('</group>')
        return '\n        '.join(p)
    return f'''<?xml version="1.0" encoding="utf-8"?>
<!-- Iruist mark: phone, Wi-Fi, monitor (same geometry as web/logo.svg, generated). -->
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="108dp" android:height="108dp"
    android:viewportWidth="108" android:viewportHeight="108">
    <group android:translateX="{off:.2f}" android:translateY="{off:.2f}" android:scaleX="{k}" android:scaleY="{k}">
        {layer(LAV, LAV, 1.5, 1.6)}
        {layer(NAVY, CREAM, 0, 0)}
        <group android:rotation="{phone_rot[0]}" android:pivotX="{phone_rot[1]}" android:pivotY="{phone_rot[2]}">
            <path android:pathData="{circ(*gold)}" android:fillColor="{GOLD}" android:strokeColor="{NAVY}" android:strokeWidth="1.5"/>
        </group>
    </group>
</vector>
'''

def notify():
    # 24dp white silhouette: the 64 geometry scaled down, strokes only.
    k = 24 / 64
    return f'''<?xml version="1.0" encoding="utf-8"?>
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="24dp" android:height="24dp" android:viewportWidth="64" android:viewportHeight="64">
    <group android:rotation="{phone_rot[0]}" android:pivotX="{phone_rot[1]}" android:pivotY="{phone_rot[2]}">
        <path android:pathData="{phone}" android:strokeColor="#FFFFFF" android:strokeWidth="4.5" android:strokeLineJoin="round"/>
    </group>
    {''.join(f'<path android:pathData="{a}" android:strokeColor="#FFFFFF" android:strokeWidth="4.5" android:strokeLineCap="round"/>' for a in arcs)}
    <path android:pathData="{mon}" android:strokeColor="#FFFFFF" android:strokeWidth="4.5" android:strokeLineJoin="round"/>
    <path android:pathData="{stand}" android:strokeColor="#FFFFFF" android:strokeWidth="4.5" android:strokeLineCap="round"/>
    <path android:pathData="{circ(*dot)}" android:fillColor="#FFFFFF"/>
</vector>
'''

root = sys.argv[1] if len(sys.argv) > 1 else __import__("os").path.dirname(__import__("os").path.dirname(__import__("os").path.abspath(__file__)))
open(root + '/crates/desktop/web/logo.svg', 'w', newline='\n').write(svg())
open(root + '/android/app/src/main/res/drawable/ic_launcher_fg.xml', 'w', newline='\n').write(android_fg())
open(root + '/android/app/src/main/res/drawable/ic_notify.xml', 'w', newline='\n').write(notify())

# Windows icon and the app's raw tray/window icons, rendered from logo.svg (needs playwright + Pillow).
from playwright.sync_api import sync_playwright
from PIL import Image
import io
svg = open(root + '/crates/desktop/web/logo.svg', encoding='utf-8').read()
png = {}
with sync_playwright() as p:
    b = p.chromium.launch()
    for n in (256, 64, 32):
        pg = b.new_page(viewport={'width': n, 'height': n})
        pg.set_content(f'<body style="margin:0;background:transparent">{svg}</body>')
        pg.evaluate(f"const s=document.querySelector('svg');s.setAttribute('width','{n}');s.setAttribute('height','{n}')")
        png[n] = Image.open(io.BytesIO(pg.screenshot(omit_background=True, clip={'x': 0, 'y': 0, 'width': n, 'height': n}))).convert('RGBA')
        pg.close()
    b.close()
png[256].save(root + '/crates/desktop/assets/iruist.ico', sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
for n in (64, 32):
    open(root + f'/crates/desktop/assets/icon{n}.rgba', 'wb').write(png[n].tobytes())
print('logo assets written')
