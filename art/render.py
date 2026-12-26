#!/usr/bin/env python3
"""Regenerates all the art of the app. Needs: pip install bpy numpy pillow (Blender 5 as a module; no screen, no GPU).

    python3 art/render.py             # assets/*.png, *.json, icono.ico, installer/lateral.bmp
    python3 art/render.py --preview   # the same, plus contact sheets (4x) and GIFs (6x) in /tmp/art

art/voxel.py   shapes, colours, rig and poses of the chick and its egg (edit this one)
art/engine.py  cubes to pixels: Blender finds the visible faces, numpy gives each one a palette colour
art/make_art.py  crops and jar, drawn by hand as text
"""
import io, json, math, os, struct, sys; sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from PIL import Image
import voxel as v
from engine import Grid, draw, ink_line
import make_art
ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'); OUT = os.path.join(ROOT, 'assets'); hx = v.hx
sheet = make_art.sheet
def save_json(name, d): open(f'{OUT}/{name}.json', 'w').write(json.dumps(d))

# ---------- marks drawn flat over a picture: letters of sleep and a drop of worry ----------
GLYPH = {'Z': ['11111', '...1.', '..1..', '.1...', '11111'], 'z': ['1111', '..1.', '.1..', '1111'], 'd': ['.b.', 'bwb', 'bbb', '.b.'], 'e': ['b', 'b']}
def stamp(im, glyph, x, y):
    t = Image.new('RGBA', im.size); C = {'1': hx('fff6dc'), 'b': hx('8fd0f0'), 'w': hx('eaf8ff')}
    for r, row in enumerate(GLYPH[glyph]):
        for q, ch in enumerate(row):
            if ch != '.' and 0 <= x + q < im.width and 0 <= y + r < im.height: t.putpixel((x + q, y + r), C[ch] + (255,))
    t = ink_line(t); im.paste(t, (0, 0), t)
def mark(im, m):
    for kind, i in m:
        if kind == 'z':
            for g, x, y in ([('z', 36, 17)], [('z', 37, 15), ], [('z', 36, 17), ('Z', 39, 6)], [('Z', 40, 4)])[i]: stamp(im, g, x, y)
        else: stamp(im, 'd', 39 + (i == 2), (13, 15, 18)[i])
    return im

# ---------- the pictures ----------
def egg_grid(n): return Grid(n, n, 1, 32 / n, ground=1)
def eggs(n):
    g = egg_grid(n); return [draw(g, *v.egg_pose(g, f, n < 24)) for f in v.EGG_FRAMES]
def logo(n):
    if n <= 32: g = egg_grid(n); return draw(g, *v.logo_pose(g, True))
    if n == 48: g = Grid(48, 48, 1, .75, ground=2); return draw(g, *v.logo_pose(g))
    g = Grid(n, n, n // 32, 1.12, ground=n // 16); return draw(g, *v.logo_pose(g), outline=n // 64)
def save_ico(path, sizes=(16, 20, 24, 32, 48, 64, 128, 256)):
    blobs = []
    for s in sizes: b = io.BytesIO(); logo(s).save(b, 'PNG'); blobs.append(b.getvalue())
    with open(path, 'wb') as f:
        f.write(struct.pack('<HHH', 0, 1, len(sizes))); off = 6 + 16 * len(sizes)
        for s, b in zip(sizes, blobs): f.write(struct.pack('<BBBBHHII', s % 256, s % 256, 0, 0, 1, 32, len(b), off)); off += len(b)
        for b in blobs: f.write(b)
def lateral():
    """Side picture of the installer: 164x314, drawn at half size."""
    W, H = 82, 157; im = Image.new('RGB', (W, H)); mix = lambda a, b, t: tuple(round(a[i] + (b[i] - a[i]) * t) for i in range(3))
    for y in range(H): im.paste(mix(hx('5a8fd0'), hx('ffd9a8'), min(1, (y // 8) * 8 / 96)), (0, y, W, y + 1))
    for cx, cy, w in ((8, 14, 24), (54, 27, 20), (4, 42, 16)):
        for x in range(w):
            for y in range(6):
                if (y > 1 or w * .2 < x < w * .6) and not (y == 5 and x in (0, w - 1)): im.putpixel((min(W - 1, cx + x), cy + y), hx('ffffff') if y < 5 else hx('dcecf4'))
    for x in range(W):
        for y in range(H):
            if y > 92 + math.sin(x / 11) * 4: im.putpixel((x, y), hx('86bb94'))
            if y > 104 + math.sin(x / 15 + 1) * 2: im.putpixel((x, y), hx('66a843'))
            if y > 126: im.putpixel((x, y), hx('54301b' if (y - 126) % 6 == 0 else '6d4326'))
    for x in range(20, 64):                                             # the shade under the egg, in whole pixels
        for y in range(108, 116):
            if ((x - 42) / 22) ** 2 + ((y - 111.5) / 4) ** 2 < 1: im.putpixel((x, y), hx('4f8f2f'))
    egg = logo(64); im.paste(egg, (9, 52), egg)
    for i, c in enumerate(('trigo', 'calabaza', 'zanahoria', 'girasol')): s = make_art.parse(make_art.ART[c]); im.paste(s, (3 + i * 20, 122), s)
    return im.resize((164, 314), Image.NEAREST)

def build():
    """Returns {name: (frames, [(frame, ms)...])} of everything that moves, and writes the files."""
    anim = {}; seq = [[v.EGG_FRAMES.index(n), t] for n, t in v.EGG_SEQ]; assert sum(t for _, t in seq) == 4000
    for n in (16, 20, 24, 32): fr = eggs(n); sheet(fr).save(f'{OUT}/huevo-{n}.png'); anim[f'huevo-{n}'] = (fr, seq)
    save_json('huevo', {'frames': v.EGG_FRAMES, 'sequence': seq})
    save_ico(f'{OUT}/icono.ico'); logo(256).save(f'{OUT}/icono.png'); lateral().save(f'{ROOT}/installer/lateral.bmp')
    # start: hatch once, then loop
    g = Grid(96, 96, 2, 2 / 3, ground=4); hatch, dance = v.start_frames(); fr = [draw(g, *v.start_pose(g, a)) for _, _, a in hatch + dance]; h = len(hatch)
    turn = [h + i for part in (range(8), range(8), range(8, 16), range(8, 16)) for i in part]
    first = [[i, t] for i, (_, t, _) in enumerate(hatch)]; dances = [[i, dance[i - h][1]] for i in turn]; assert sum(t for _, t in first) == 1200
    sheet(fr).save(f'{OUT}/inicio.png'); anim['inicio'] = (fr, first + dances)
    save_json('inicio', {'size': 96, 'frames': [n for n, _, _ in hatch + dance], 'hatch': first, 'dance': dances, 'still': h - 1})
    # poses
    g = Grid(48, 48, 1, 2 / 3, ground=2); names, fr, poses = [], [], {}
    for pose, steps in v.POSES.items():
        for n, _, a in steps:
            if a is not None and n not in names: parts, faces, marks = v.app_pose(g, a); fr.append(mark(draw(g, parts, faces), marks)); names.append(n)
        poses[pose] = {'sequence': [[names.index(n), t] for n, t, _ in steps], 'still': names.index(steps[2 if pose in ('jump', 'sleep') else 0][0])}; anim['pollo-' + pose] = (fr, poses[pose]['sequence'])
    sheet(fr).save(f'{OUT}/pollo.png'); save_json('pollo', {'size': 48, 'frames': names, 'poses': poses})
    return anim

def preview(anim, to='/tmp/art'):
    os.makedirs(to, exist_ok=True); BG = [hx(c) for c in ('6aa544', '2c3468', 'f3dfb0')]
    def on(im, c, z): o = Image.new('RGB', (im.width * z, im.height * z), c); q = im.resize(o.size, Image.NEAREST); o.paste(q, (0, 0), q); return o
    done = set()
    for name, (fr, seq) in anim.items():
        key = name.split('-')[0] if name.startswith('pollo') else name
        if key not in done:
            done.add(key); cols = 8; w, h = fr[0].size; rows = -(-len(fr) // cols); o = Image.new('RGB', (w * 4 * cols, h * 4 * rows * 3))
            for b, c in enumerate(BG):
                for i, im in enumerate(fr): o.paste(on(im, c, 4), (i % cols * w * 4, (b * rows + i // cols) * h * 4))
            o.save(f'{to}/hoja-{key}.png')
        steps = seq * (1 if name == 'inicio' or name.startswith('huevo') else 2); pics = []
        for i, _ in steps: r = [on(fr[i], c, 6) for c in BG]; o = Image.new('RGB', (r[0].width * 3, r[0].height)); [o.paste(q, (n * q.width, 0)) for n, q in enumerate(r)]; pics.append(o)
        pics[0].save(f'{to}/{name}.gif', save_all=True, append_images=pics[1:], duration=[t for _, t in steps], loop=0, disposal=1)
    for n in (16, 20, 24, 32, 48, 64, 128, 256): im = logo(n); z = max(1, 256 // n); o = Image.new('RGB', (im.width * z * 3, im.height * z)); [o.paste(on(im, c, z), (i * im.width * z, 0)) for i, c in enumerate(BG)]; o.save(f'{to}/icono-{n}.png')
    Image.open(f'{ROOT}/installer/lateral.bmp').resize((656, 1256), Image.NEAREST).save(f'{to}/lateral.png')

if __name__ == '__main__':
    a = build()
    if '--preview' in sys.argv: preview(a)
    for f in sorted(os.listdir(OUT)):
        if f.endswith('.png'): print(f, Image.open(f'{OUT}/{f}').size)
