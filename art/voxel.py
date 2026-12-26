#!/usr/bin/env python3
"""The mascot of Egg-N-Play, defined once: shapes, colours, rig and voxels.

Everything the app shows of the chick and its egg is regenerated with ONE command (needs bpy, numpy, Pillow):

    python3 art/render.py            # writes assets/, installer/lateral.bmp
    python3 art/render.py --preview  # the same, plus contact sheets and GIFs in /tmp/art

How it works: each part is a small implicit shape in "art units" (the egg is 28 units tall). A pose places the
parts, the space is cut into cubes, and the cubes are painted with a ramp of 5 colours per material. The cubes
always stay on the same grid, so parts move by whole cubes and nothing shimmers between frames.
Axes: x right, y away from the viewer, z up; the ground is z = 0.
"""
import math
import numpy as np

hx = lambda s: tuple(int(s[i:i + 2], 16) for i in (0, 2, 4))
INK = hx('3b2418')
# Ramps, light to dark. Hues lean to yellow in the light and to red in the shade.
RAMPS = {
    'down':  ('ffeba6', 'ffd27a', 'f9b252', 'e08a3a', 'b8602c'),   # golden apricot feathers
    'belly': ('fff6dc', 'ffecc0', 'fbd592', 'e8ae66', 'c07c40'),
    'wing':  ('ffd98a', 'fbbd5c', 'ec9a42', 'c97231', '9c4d25'),
    'ear':   ('fff0a8', 'ffe588', 'f4c542', 'd69a2f', 'b5812a'),   # the wheat ear on its head
    'straw': ('e8c465', 'd6a94c', 'b98a38', '9a6f24', '6f4a2a'),
    'green': ('a9d65a', '86c23f', '66a336', '4f8f2f', '2f6424'),   # neckerchief, leaf mark
    'beak':  ('ffb04a', 'f8923a', 'f07f2a', 'd9641f', 'b8481a'),
    'foot':  ('ff9f7c', 'f58264', 'e36a50', 'c9503c', '9a3a2e'),   # coral
    'shell': ('fffbee', 'fff2d2', 'f6e0b2', 'e2bf86', 'bd8f58'),
    'speck': ('f7c08a', 'efab6e', 'e09a5c', 'c98048', 'a5683a'),   # apricot speckles
    'inner': ('dcb47c', 'c4955c', 'a37243', '80512f', '5e3a22'),   # inside of the shell
    'sack':  ('ecc890', 'd9ac6c', 'c08f52', '9d6e3c', '74492a'),
    'rope':  ('f6dcae', 'e6c084', 'c98d52', 'a56c3b', '7a4a26'),
    'twig':  ('c98d52', 'b57a45', '8a5a34', '6d4326', '54301b'),
    'ink':   ('3b2418',) * 5,
    'white': ('ffffff',) * 5,
    'cheek': ('ff9a78', 'fb8c6e', 'f07f64', 'dd6a55', 'b94f40'),
    'tongue': ('dd6a55',) * 5,
    'drop':  ('eaf8ff', 'cdeefb', '8fd0f0', '6cb6ea', '4f8fc4'),
}
MATS = list(RAMPS)
MI = {m: i for i, m in enumerate(MATS)}
PAL = np.array([[hx(c) for c in RAMPS[m]] for m in MATS], dtype=np.uint8)

# ------------------------------------------------------------------ small maths
def rot(axis, deg):
    a = math.radians(deg); c, s = math.cos(a), math.sin(a)
    return np.array({'x': [[1, 0, 0], [0, c, -s], [0, s, c]], 'y': [[c, 0, s], [0, 1, 0], [-s, 0, c]], 'z': [[c, -s, 0], [s, c, 0], [0, 0, 1]]}[axis], float)
V = lambda *a: np.array(a, float)
def ellipsoid(r):
    r = np.array(r, float)
    def f(p):
        k0 = np.linalg.norm(p / r, axis=1); k1 = np.linalg.norm(p / r ** 2, axis=1) + 1e-9
        return k0 * (k0 - 1) / k1
    return f
def capsule(a, b, ra, rb=None):
    a, b = np.array(a, float), np.array(b, float); rb = ra if rb is None else rb; ab = b - a; L = max(ab @ ab, 1e-6)
    def f(p):
        t = np.clip((p - a) @ ab / L, 0, 1)
        return np.linalg.norm(p - a - t[:, None] * ab, axis=1) - (ra + (rb - ra) * t)
    return f
def torus(R, r, flat=1.0):
    return lambda p: np.hypot(np.hypot(p[:, 0], p[:, 1]) - R, p[:, 2] * flat) - r
def smin(a, b, k):
    h = np.clip(.5 + .5 * (b - a) / k, 0, 1); return b * (1 - h) + a * h - k * h * (1 - h)

class Part:
    """One shape. `group` decides where inner lines are drawn; `front` wins where shapes overlap."""
    def __init__(s, sdf, mat, pos=(0, 0, 0), R=None, scale=1.0, group='body', front=0, bias=0, tag=None):
        s.sdf, s.mat, s.pos, s.R, s.group, s.front, s.bias, s.tag = sdf, mat, np.array(pos, float), np.eye(3) if R is None else R, group, front, bias, tag
        s.scale = np.array(scale, float) * np.ones(3)
    def local(s, p): return ((p - s.pos) @ s.R) / s.scale
    def dist(s, p): return s.sdf(s.local(p)) * s.scale.min()
    def world(s, q): return s.R @ (np.array(q, float) * s.scale) + s.pos
    def moved(s, pos, R, scale):
        """The same part inside a parent frame (parent: scale first, then turn, then move)."""
        out = Part(s.sdf, s.mat, group=s.group, front=s.front, bias=s.bias, tag=s.tag)
        M = R @ np.diag(np.ones(3) * scale) @ s.R @ np.diag(s.scale); out.A = np.linalg.inv(M); out.B = M; out.pos = R @ (np.ones(3) * scale * s.pos) + pos
        out.local = lambda p: (p - out.pos) @ out.A.T
        k = np.linalg.svd(M, compute_uv=False).min(); out.dist = lambda p: s.sdf(out.local(p)) * k
        out.world = lambda q: M @ np.array(q, float) + out.pos
        return out

# ------------------------------------------------------------------ the egg
EGG_R, EGG_UP, EGG_DOWN, EGG_MID, EGG_H = 11.6, 16.4, 11.6, 11.6, 28.0       # widest at z = EGG_MID
WALL = [1.5, .62, 1]                                                                # thickness of the shell; `wall(grid)` sets it to at least two cubes
def wall(g): WALL[:] = max(1.5, 1.75 * g.dy), max(.62, .56 * g.unit), g.unit
CRACK = 13.6                                                                  # height of the crack
def egg_field(p):
    """0 on the surface of the egg, in units; p.z measured from the ground of the egg."""
    z = p[:, 2] - EGG_MID; rz = np.where(z > 0, EGG_UP, EGG_DOWN); r = np.hypot(p[:, 0], p[:, 1])
    q = np.sqrt((r / EGG_R) ** 2 + (z / rz) ** 2); g = np.sqrt((r / EGG_R ** 2) ** 2 + (z / rz ** 2) ** 2) + 1e-9
    return np.maximum(q * (q - 1) / g, 1.0 - p[:, 2])
TEETH = [0, 1.9, -.6, 2.3, .2, 1.4, -1.0, 2.0, -.2, 1.7, -.8, 2.4]
def crack_line(phi):
    t = ((phi / (2 * math.pi)) % 1) * 12; i = np.floor(t).astype(int) % 12; f = t - np.floor(t); T = np.array(TEETH)
    return CRACK + T[i] * (1 - f) + T[(i + 1) % 12] * f
# Speckles and the leaf: (azimuth from the viewer in degrees, height, radius)
SPECKS = [(-52, 19.5, 1.5), (-20, 24, 1.1), (-34, 8.2, 1.7), (10, 4.6, 1.2), (47, 9.6, 1.5), (-8, 17.0, 1.0), (72, 17.5, 1.5), (-72, 12.5, 1.2), (36, 3.6, .9), (22, 25.4, .9)]
def egg_mat(cracks=None, plain=False):
    def f(p):
        m = np.full(len(p), MI['shell']); phi = np.arctan2(p[:, 0], -p[:, 1]); z = p[:, 2]; r = np.hypot(p[:, 0], p[:, 1])
        if plain:                                       # 16 and 20 px: a leaf of three pixels and two speckles
            U = WALL[2]; u, w = (phi - math.radians(16)) * np.maximum(r, 3), z - 18.0
            m[((np.abs(np.abs(u) - U) < U / 2) & (np.abs(w - U / 2) < U / 2)) | ((np.abs(u) < U / 2) & (np.abs(w + U / 2) < U / 2))] = MI['green']
            for a, h in ((-34, 8.6), (42, 9.0)): m[np.hypot((phi - math.radians(a)) * np.maximum(r, 3), z - h) < U * .62] = MI['speck']
        else:
            for a, h, s in SPECKS:
                m[np.hypot((phi - math.radians(a)) * np.maximum(r, 3), z - h) < s] = MI['speck']
            # the leaf: two small blades on a stem, up to the right
            u, w = (phi - math.radians(20)) * np.maximum(r, 3), z - 18.6
            for sx, tilt in ((1, 38), (-1, 52)):
                c, s = math.cos(math.radians(tilt)), math.sin(math.radians(tilt)); a = sx * u * c + w * s; b = -sx * u * s + w * c
                m[((a - 2.2) / 2.3) ** 2 + (b / 1.15) ** 2 < 1] = MI['green']
            m[(np.abs(u) < .55) & (w > -2.2) & (w < .8)] = MI['green']
        if cracks:                                      # dark line drawn between two angles
            lo, hi = cracks; d = np.abs(z - crack_line(phi)); deg = np.degrees(phi)
            m[(d < WALL[1]) & (deg > lo) & (deg < hi)] = MI['ink']
        return m
    return f
def shell_parts(kind, pos=(0, 0, 0), R=None, scale=1.0, cracks=None, holes=(), thick=None, plain=False, group=None):
    """kind: 'whole', 'cup' (lower half, hollow) or 'cap' (upper part, hollow). holes: azimuth ranges missing in the cap."""
    R = np.eye(3) if R is None else R
    thick = thick or WALL[0] / np.min(np.ones(3) * scale)
    pivot = V(0, 0, 0) if kind != 'cap' else V(0, 0, CRACK)
    def sdf(p):
        q = p + pivot; d = egg_field(q)
        if kind == 'whole': return d
        phi = np.arctan2(q[:, 0], -q[:, 1]); c = crack_line(phi); d = np.maximum(d, -(d + thick))
        d = np.maximum(d, (q[:, 2] - c) if kind == 'cup' else (c - q[:, 2]))
        deg = np.degrees(phi)
        for lo, hi, top in holes: d = np.where((deg > lo) & (deg < hi) & (q[:, 2] < top), 5, d)
        return d
    mm = egg_mat(cracks, plain)
    def mat(p):
        q = p + pivot; m = mm(q)
        if kind != 'whole': m[egg_field(q) < -thick * .66] = MI['inner']
        return m
    o = Part(sdf, mat, pos=np.array(pos, float) + pivot * 1.0, R=R, scale=scale, group=group or ('cap' if kind == 'cap' else 'shell'), front=8)
    o.smooth = lambda p: egg_field(o.local(p) + pivot); o.flip = MI['inner']                # light follows the round egg, not the thin wall
    return o
def shard(pos, R, i, size=1.0):
    """A loose piece of shell: a bent plate with three corners."""
    def f(p):
        x, z = p[:, 0] / size, p[:, 2] / size; y = p[:, 1] / size + .05 * (x * x + z * z)
        return np.maximum(np.abs(y) - (.8 if size > .9 else 1.7), np.maximum(-z - 1.7, np.maximum(.86 * x + .5 * z - 1.7, -.80 * x + .6 * z - 1.9))) * size
    return Part(f, lambda p: np.where(p[:, 2] < -.9 * size, MI['inner'], MI['shell']), pos=pos, R=R, group=f'shard{i}', front=9)

# ------------------------------------------------------------------ the chick
# Local units: the feet touch z = 0, the body is about 23 wide and 22 tall, and it looks to -y.
BODY_Z = 13.6
P0 = dict(pos=(0, 0, 0), scale=1.0, squash=1.0, roll=0, lean=0, yaw=0, body=(0, 0, 0),
          handL=None, handR=None, footL=(-4.6, -1.5, 0), footR=(4.6, -1.5, 0), toeL=0, toeR=0, kneeL=None, kneeR=None, legs=True, crest=0,
          eyes='open', beak='closed', look=(0, 0), face=(0, 0), cheeks=True, snap=None, grid=None, gap=None, knot=True, ear=4, brow=False)
def chick_parts(**kw):
    c = {**P0, **kw}; parts = []; add = parts.append
    head, belly = ellipsoid((10.3, 9.8, 9.0)), ellipsoid((11.0, 10.2, 7.6))
    body = lambda p: smin(head(p - V(0, 0, 2.4)), belly(p - V(0, 0, -3.4)), 2.0)
    def bmat(p):
        m = np.full(len(p), MI['down']); m[((p[:, 0] / 8.0) ** 2 + ((p[:, 2] + 8.0) / 6.4) ** 2 < 1) & (p[:, 1] < 0)] = MI['belly']; return m
    add(Part(body, bmat, group='body', tag='body'))
    # neckerchief: a band all round and a triangle in front with a knot on the side
    def scarf(p):
        z = p[:, 2] + 2.5; b = body(p); band = np.maximum(b - 1.0, np.abs(z) - 1.05)
        tri = np.maximum(b - 1.1, np.maximum(z, np.abs(p[:, 0] + 1.2) * .8 - (z + 4.6))); tri = np.where(p[:, 1] < 0, tri, 9)
        return np.minimum(band, tri)
    add(Part(scarf, 'green', group='scarf', front=2))
    for a, l in ((118, 3.4), (160, 2.8)) if c['knot'] else ():                 # the two ends of the knot, on the viewer's right
        add(Part(ellipsoid((l, 1.3, 1.45)), 'green', pos=V(9.6, -5.6, -2.6) + rot('y', a - 90) @ V(l * .7, 0, 0), R=rot('y', a - 90), group='scarf', front=2))
    # wheat ear: a short stem and pairs of plump grains, bending with `crest` degrees
    bend = c['crest']; n = c['ear']; at = V(.4, -.6, 9.8); d = 8 + bend * .35
    husk = lambda p: np.where(p[:, 2] < -.7, MI['straw'], MI['ear'])          # the dark foot of each grain draws the V of the ear
    if (c['snap'] or 0) > 1.05:                           # big cubes: fewer, plumper grains on a dark stem
        d = 6 + bend * .35
        for i in range(n):
            T = rot('y', d); add(Part(capsule((0, .4, -.6), (0, .4, 2.6), .95), 'straw', pos=at, R=T, group='crest', front=0))
            for sg in (-1, 1) if i < n - 1 else (0,): add(Part(ellipsoid((1.5, 1.5, 2.0 if sg else 2.3)), 'ear', pos=at + T @ V(sg * 1.85, 0, 1.6), R=rot('y', d + sg * 30), group=f'crest{i}', front=1))
            at = at + T @ V(0, 1.3, 2.35); d += 7 + bend * .3
        n = 0
    for i in range(n):                                    # rows of two grains; each row is a little behind the one below
        T = rot('y', d); w = 1.0 if i < n - 2 else .85
        add(Part(capsule((0, .5, -.6), (0, .5, 2.6), 1.15), 'ear', pos=at, R=T, group='crest', front=0))
        if i == n - 1: add(Part(ellipsoid((1.35, 1.5, 2.5)), husk, pos=at + T @ V(0, 0, 1.7), R=T, group=f'crest{i}', front=1)); break
        for sg in (-1, 1): add(Part(ellipsoid((1.35, 1.5, 2.0)), husk, pos=at + T @ V(sg * 1.75 * w, 0, 1.5), R=rot('y', d + sg * 44), group=f'crest{i}', front=1))
        at = at + T @ V(0, 1.0, 2.3); d += 8 + bend * .3
    # tail: three stubby feathers behind
    for a in (-24, 0, 24): add(Part(ellipsoid((1.7, 4.2, 2.0)), 'wing', pos=rot('z', a) @ V(0, 11.0, -3.6), R=rot('z', a) @ rot('x', 30), group='tail'))
    # wings: from the shoulder to the hand
    for k, sg in (('handL', -1), ('handR', 1)):
        S = V(sg * 9.8, -.5, -1.6); H = c[k]; rest = H is None; H = V(sg * 13.0, -1.0, -6.4) if rest else np.array(H, float)
        n = capsule(S, H, 2.7, 1.7)
        tip = lambda p, S=S, H=H: np.where((p - S) @ (H - S) / ((H - S) @ (H - S)) > .72, MI['belly'], MI['wing'])     # cream feather tips, so the hands read
        add(Part((lambda f, S: lambda p: f(S + (p - S) * V(1, .8, 1)))(n, S), tip, group='wing' + k[-1], front=3))
    B = rot('z', c['yaw']) @ rot('y', c['roll']) @ rot('x', -c['lean'])
    q = c['squash']; w = 1 / math.sqrt(q); sc = V(w, w, q)
    # the body stands on its feet: squash and turns keep the ground
    k_ = c['snap'] or 1e-6; near = lambda v: np.round(np.array(v, float) / k_) * k_        # whole cubes only
    base = near(V(*c['body']) * c['scale']) / c['scale'] + V(0, 0, BODY_Z - 9.6 + 9.6 * q)
    out = [p.moved(base, B, sc) for p in parts]
    if c['legs']:
        for k, sg in (('footL', -1), ('footR', 1)):
            F = np.array(c[k], float); toe = c['toe' + k[-1]]; hip = base + B @ (sc * V(sg * 4.2, -.5, -8.2)); knee = (hip + F) / 2 + V(0, -1.2, 0)
            if c['knee' + k[-1]] is not None: knee = np.array(c['knee' + k[-1]], float)
            an = F + V(0, .6, 1.3)
            out.append(Part(capsule(hip, knee, 1.45), 'foot', group='leg' + k[-1])); out.append(Part(capsule(knee, an, 1.45), 'foot', group='leg' + k[-1]))
            for a in (-34, 0, 34):
                out.append(Part(ellipsoid((1.25, 2.9, 1.0)), 'foot', pos=F + rot('x', -toe) @ rot('z', a + sg * 8) @ V(0, -1.9, .95), R=rot('x', -toe) @ rot('z', a + sg * 8), group='leg' + k[-1], front=1))
    W = [p.moved(near(c['pos']), np.eye(3), V(1, 1, 1) * c['scale']) for p in out]
    return W, dict(eyes=c['eyes'], beak=c['beak'], look=c['look'], face=c['face'], cheeks=c['cheeks'], gap=c['gap'], brow=c['brow'], yaw=c['yaw'], body=W[0], scale=c['scale'], **({'grid': c['grid']} if c['grid'] else {}))

# The face is painted by hand, cube by cube, on the front of the body. It is anchored to one cube, so it never breaks up.
# K ink, W white, B/b beak light/dark, T tongue, C cheek. Two grids: L (body over 19 cubes wide), M (13 to 19), S (below).
EYES = {
    'L': {'open': ['KKK', 'WKK', 'KKK', 'KKK'], 'blink': ['...', '...', 'KKK', '...'], 'wide': ['KKKK', 'KWWK', 'KWKK', 'KKKK'],
          'happy': ['.KK.', 'K..K', '....', '....'], 'sleep': ['....', '....', 'K..K', '.KK.'], 'down': ['...', 'KKK', 'KKK', 'WKK'], 'worry': ['.KK.', 'KWKK', 'KKKK', '.KK.'], 'up': ['KWK', 'KKK', 'KKK', '...']},
    'M': {'open': ['KK', 'WK', 'KK'], 'blink': ['..', '..', 'KK'], 'happy': ['.K.', 'K.K', '...'], 'sleep': ['...', 'K.K', '.K.'], 'wide': ['KK', 'WK', 'KK'], 'down': ['..', 'KK', 'WK'], 'worry': ['..', 'WK', 'KK']},
    'S': {'open': ['K', 'K'], 'blink': ['.', 'K'], 'happy': ['K', '.'], 'sleep': ['.', 'K'], 'wide': ['K', 'K'], 'down': ['.', 'K'], 'worry': ['K', 'K']},
}
BEAKS = {
    'L': {'closed': ['.BB.', 'BBBB', '.bb.'], 'open': ['.BB.', 'BBBB', 'bTTb', '.bb.'], 'worry': ['.BB.', 'BbbB', '....']},
    'M': {'closed': ['BBB', '.b.'], 'open': ['BBB', 'bTb', '.b.'], 'worry': ['.B.', 'BbB']},
    'S': {'closed': ['BB', 'bb'], 'open': ['BB', 'TT'], 'worry': ['BB', 'bb']},
}

def tucked(parts, k=1.0, wings=True, closed=False):
    """The chick inside the shell (shell scale k): nothing pokes through, only the wings may cross the edge."""
    k = k * np.ones(3)
    for p in parts:
        if wings and p.group.startswith('wing'): p.front = 12; continue
        d0 = p.dist; p.dist = (lambda f: lambda q: np.maximum(f(q), np.where(q[:, 2] < (99 if closed else CRACK + 3) * k[2], (egg_field(q / k) + WALL[0] / k[0] * .8) * k[0], -99)))(d0)
    return parts

# ------------------------------------------------------------------ props
def sack(pos, R=None, k=1.0):
    R = np.eye(3) if R is None else R; o = []
    bag = lambda p: smin(ellipsoid((9.6, 7.0, 5.4))(p), ellipsoid((5.4, 4.4, 3.4))(p - V(-.6, 0, 3.4)), 2.2)
    def m(p):
        t = np.full(len(p), MI['sack'])
        if True:
            for sx, tilt in ((1, 38), (-1, 52)):
                c, s = math.cos(math.radians(tilt)), math.sin(math.radians(tilt)); u, w = p[:, 0] + .8, p[:, 2] + 2.4; a = sx * u * c + w * s; b = -sx * u * s + w * c
                t[(((a - 2.7) / 2.9) ** 2 + (b / 1.6) ** 2 < 1) & (p[:, 1] < 0)] = MI['green']
        return t
    o.append(Part(bag, m, group='sack', front=4)); o.append(Part(lambda p: torus(2.2, .95)(p), 'rope', pos=(-.6, 0, 6.6), group='sack', front=5))
    o.append(Part(ellipsoid((4.8, 3.2, 1.7)), 'sack', pos=(-1.0, 0, 8.6), R=rot('y', -10), group='sack', front=4))
    return [p.moved(np.array(pos, float), R, k) for p in o]
def nest(pos, k=1.0, front=5):
    o = [Part(torus(9.4, 3.0, 1.0), 'straw', pos=(0, 0, 3.0), group='nest', front=front), Part(ellipsoid((8.6, 8.6, 1.2)), 'inner', pos=(0, 0, 1.4), group='nest', front=front - 1)]
    for i in range(22):                               # loose straws, always the same ones
        a = i * 2.399; z = 1.2 + (i * 7 % 11) * .42; t = (i * 5 % 7 - 3) * 9; r = 11.6 - abs(z - 3) * .5
        o.append(Part(capsule((-3.4, 0, 0), (3.4, 0, 0), .85), ('ear', 'twig', 'rope')[i % 3], pos=(math.cos(a) * r, math.sin(a) * r, z), R=rot('z', math.degrees(a) + 90) @ rot('y', t), group='nest', front=front + 1))
    return [p.moved(np.array(pos, float), rot('x', 13), k) for p in o]
def lasso(hand, phase, center, rx=6.4, rz=2.7, r=.42):
    """A rope ring spinning over the head, seen from a little below; the rope runs from the hand to its knot. World units, phase 0..1."""
    a = 2 * math.pi * phase; w = rot('y', 9 * math.sin(a)); c = np.array(center, float); pt = lambda t: c + w @ V(rx * math.cos(t), 1.6 * math.sin(t), rz * math.sin(t))
    line = [pt(2 * math.pi * i / 14) for i in range(15)]; thin = lambda f: lambda p: f(p * V(1, .3, 1)); fl = lambda v: np.array(v, float) * V(1, .3, 1)
    o = [Part(thin(capsule(fl(p), fl(q), r)), 'rope', group='lasso', front=7) for p, q in zip(line, line[1:])]
    k = pt(-math.pi / 2 + a); return o + [Part(thin(capsule(fl(hand), fl(k), r)), 'rope', group='lasso', front=7), Part(ellipsoid((.9, 1.4, .9)), 'straw', pos=k, group='lasso', front=8)]

# ------------------------------------------------------------------ poses. Each returns (parts, faces) for a grid
def ease(t): return t * t * (3 - 2 * t)
SH = [(-60, 60), (60, 180), (-180, -60)]
def shards(t, k=1.0, z0=20.0, spread=1.0, n=4, size=1.0, x0=0, up=1.0):
    """Pieces of the cap flying out at time t (0..1)."""
    o = []
    for i in range(n):
        a = (-1.0, .95, -.42, .5, .05)[i]; vx = a * 13 * spread; h = (5.5, 7, 10.5, 9.5, 12)[i] * up
        p = V(x0 + vx * (.45 + .75 * t), -3 + i, z0 + h * (2.3 * t - 1.75 * t * t) + abs(a) * -2.5)
        o.append(shard(p * V(k, k, k), rot('y', a * 60 + t * 200 * (1 if i % 2 else -1)), i, size * k))
    return o

# --- the small egg of the header, the tray and the taskbar (4 s) ---
EGG_FRAMES = ['rest', 'left', 'right', 'crack1', 'crack2', 'crack3', 'peek', 'crouch', 'burst1', 'burst2', 'burst3', 'chick', 'blink', 'flap1', 'flap2', 'back1', 'back2', 'back3']
EGG_SEQ = [('rest', 1000), ('left', 90), ('right', 90), ('left', 80), ('rest', 150), ('crack1', 170), ('right', 0), ('crack2', 170), ('crack3', 170), ('peek', 280), ('crouch', 100),
           ('burst1', 70), ('burst2', 80), ('burst3', 90), ('chick', 380), ('blink', 110), ('chick', 170), ('flap1', 90), ('flap2', 90), ('flap1', 90), ('flap2', 90), ('chick', 150), ('back1', 90), ('back2', 100), ('back3', 100), ('rest', 0)]
EGG_SEQ = [(n, t) for n, t in EGG_SEQ if t]
def egg_pose(g, name, tiny=False):
    """tiny: 16 and 20 px, with a larger head and no small marks."""
    un = g.unit; wall(g)
    lean = {'left': -7, 'right': 7, 'crack1': 4, 'crack2': -5}.get(name, 0)
    crack = {'crack1': (-24, 22), 'crack2': (-62, 42), 'crack3': (-181, 181), 'back3': (-181, 181)}.get(name)
    if name in ('rest', 'left', 'right', 'crack1', 'crack2', 'crack3', 'back3'):
        sq = {'back3': .94}.get(name, 1); return [shell_parts('whole', R=rot('y', lean), cracks=crack, plain=tiny, scale=V(1 / math.sqrt(sq), 1 / math.sqrt(sq), sq))], []
    ch = dict(scale=.82 if not tiny else .92, legs=False, snap=un, eyes='open', knot=False, ear=3 if not tiny else 2, face=(0, 1))
    if tiny: ch.update(cheeks=False, grid='S', gap=2, face=(1 if un < 1.7 else 0, 1))
    elif un > 1.2: ch.update(gap=2)
    z = 3.0 if tiny else 4.0; sc = 1.0; parts = []
    hands = ((-9.2, -8.6, -2.2), (9.2, -8.6, -2.2))                          # both wings rest on the rim
    if name in ('peek', 'crouch'):
        sq = .92 if name == 'crouch' else 1; sc = V(1 / math.sqrt(sq), 1 / math.sqrt(sq), sq)
        parts = [shell_parts('cup', plain=tiny, scale=sc), shell_parts('cap', plain=tiny, holes=[(-46, 30, 20.5)], scale=sc, pos=(0, 0, 0 if sq == 1 else -1))]
        z = 1.0 if sq == 1 else -1; ch.update(cheeks=False, face=(-2, 1))
    elif name == 'burst1': parts = [shell_parts('cup', plain=tiny), shell_parts('cap', plain=tiny, pos=(0, 0, 5.0), holes=[(-46, 30, 20.5)])]; z = -1.5; ch.update(squash=1.06, eyes='blink')
    elif name == 'burst2': parts = [shell_parts('cup', plain=tiny)] + shards(.25, z0=19); z = 5.0; ch.update(squash=1.08, eyes='happy', crest=-14, beak='open', **({} if tiny else dict(handL=(-14, -2, 5), handR=(14, -2, 5))))
    elif name == 'burst3': parts = [shell_parts('cup', plain=tiny)] + (shards(.78, z0=17) if not tiny else []); z = 2.0; ch.update(squash=.93, eyes='happy', handL=(-13.6, -3, 1), handR=(13.6, -3, 1), crest=16, beak='open')
    elif name in ('chick', 'blink'): parts = [shell_parts('cup', plain=tiny)]; ch.update(handL=hands[0], handR=hands[1], eyes='open' if name == 'chick' else 'blink')
    elif name == 'flap1': parts = [shell_parts('cup', plain=tiny)]; z = 5.0; ch.update(handL=(-14.4, -2, 5.5), handR=(14.4, -2, 5.5), crest=-10, eyes='happy', beak='open')
    elif name == 'flap2': parts = [shell_parts('cup', plain=tiny)]; z = 2.0; ch.update(handL=(-14.2, -4, -4), handR=(14.2, -4, -4), crest=12, eyes='happy', beak='open')
    elif name == 'back1' and tiny: parts = [shell_parts('cup', plain=True), shell_parts('cap', plain=True, pos=(0, 0, 6.0))]; z = 0; ch.update(eyes='blink', squash=.96)
    elif name == 'back1': parts = [shell_parts('cup', plain=tiny)] + shards(.42, z0=18, spread=.8); z = .4; ch.update(eyes='wide' if not tiny else 'open', crest=8, squash=.96)
    elif name == 'back2': parts = [shell_parts('cup', plain=tiny), shell_parts('cap', plain=tiny, pos=(0, 0, 4.0))]; z = -5; ch.update(eyes='blink', crest=30, squash=.94)
    p, f = chick_parts(pos=(0, 0, z), **ch)
    if name in ('peek', 'crouch', 'burst1', 'back2'): p = [q for q in p if q.group in (('body',) if name != 'burst1' else ('body', 'scarf'))]
    return parts + tucked(p, sc, closed=name in ('peek', 'crouch', 'back2')), [f]

# --- the start: hatch (1.2 s) and the gallop on the shell ---
KS, KC = .66, .56                                                         # size of the shell and of the chick
def start_frames():
    """List of (name, ms, dict). The dance has 8 frames of reins and 8 of lasso; the loop plays each twice."""
    hatch = [('still', 110, {}), ('ready', 60, dict(sq=.93)), ('tilt1', 60, dict(lean=-9, hop=.7)), ('tilt2', 60, dict(lean=8, crack=(-24, 22))), ('tilt3', 60, dict(lean=-7, crack=(-62, 42), hop=.7)),
             ('cracked', 70, dict(crack=(-181, 181))), ('peek', 200, dict(hole=1)), ('coil', 80, dict(hole=1, sq=.90)), ('burst1', 60, dict(cap=5, z=2)), ('burst2', 70, dict(sh=.22, z=6.4)),
             ('burst3', 70, dict(sh=.52, z=8)), ('burst4', 70, dict(sh=.80, z=6.4)), ('land', 110, dict(sh=1.05, z=0)), ('grin', 120, dict(z=0, grin=1))]
    dance = [(f'reins{i}', 65, dict(beat=i, move='reins')) for i in range(8)] + [(f'lasso{i}', 65, dict(beat=i, move='lasso')) for i in range(8)]
    return hatch, dance
def start_pose(g, a):
    un = g.unit; wall(g); near = lambda v: round(v / un) * un
    if 'move' not in a and 'z' not in a:
        sq = a.get('sq', 1); sc = V(1 / math.sqrt(sq), 1 / math.sqrt(sq), sq) * KS; R = rot('y', a.get('lean', 0)); up = near(a.get('hop', 0))
        if not a.get('hole'): return [shell_parts('whole', R=R, scale=sc, cracks=a.get('crack'), pos=(0, 0, up))], []
        parts = [shell_parts('cup', scale=sc), shell_parts('cap', scale=sc, pos=(0, 0, CRACK * (sc[2] - 1)), holes=[(-46, 30, 20.5)])]
        p, f = chick_parts(scale=KC, pos=(0, 0, 1.4 - (1 - sq) * 8), legs=False, snap=un, cheeks=False, face=(-2, -2), grid='M'); return parts + tucked([q for q in p if q.group == 'body'], sc, closed=True), [f]
    rim = CRACK * KS; Y = -6.6                                              # it stands on the near edge of the shell
    if 'move' not in a:                                                    # it jumps out and lands on the edge
        z = a['z']; t = a.get('sh'); parts = [shell_parts('cup', scale=KS)]
        if 'cap' in a: parts.append(shell_parts('cap', scale=KS, pos=(0, 0, CRACK * (KS - 1) + a['cap']), holes=[(-46, 30, 20.5)]))
        if t is not None: parts += shards(t, k=KS, z0=19, spread=1.35, size=1.0)
        if 'cap' in a: p, f = chick_parts(scale=KC, pos=(0, 0, z), legs=False, squash=1.08, eyes='blink', snap=un, grid='M'); return parts + tucked([q for q in p if not q.group.startswith('crest')], KS), [f]
        air = z > 0; fly = dict(grid='M', squash=1.10 if a.get('sh', 1) < .5 else 1.03 if air else (.84 if t else 1.0), eyes='happy', beak='open', crest=-16 if a.get('sh', 1) < .5 else (4 if air else 22 if t else 0))
        fly.update(handL=(-14, -2, 6) if air else (-13.4, -5, -4), handR=(14, -2, 6) if air else (13.4, -5, -4))
        if air: fly.update(footL=(-6.5, -3, -1.2), footR=(6.5, -3, -1.2), toeL=-35, toeR=-35)
        else: fly.update(footL=(-6, -1.5, 0), footR=(6, -1.5, 0))
        y = Y * (0 if t == .22 else .5 if t == .52 else 1)
        p, f = chick_parts(scale=KC, pos=(0, y, rim * (.55 if t == .22 else .72 if air else 1) + z * (1 if air else 0) - (0 if not air else 1.5)), snap=un, **fly); return parts + p, [f]
    i = a['beat']; side = -1 if i < 4 else 1; q = i % 4                        # one hop is 4 frames: land, push, air, fall
    H = (0, .5, 2.4, 1.4)[q]; sq = (.86, .97, 1.07, 1.02)[q]; rock = side * (5, 4, 0, -3)[q]; crest = side * (4, 2, -2, -4)[q] + (14, 2, -14, -8)[q]
    stand = dict(foot=(side * 4.4, -1.5, 0), toe=0); knee = (6.4, 5.4, 3.0, 2.2)[q]
    other = (-side * 11.4, -5.5, knee - 2.6); lift = 0 if q < 2 else (1.6, .8)[q - 2]
    k = dict(scale=KC, grid='M', squash=sq, roll=side * (5, 3, 0, -2)[q], body=(side * (1.6, 1.2, 0, -.8)[q], 0, 0), crest=crest, snap=un)
    A, B = ('L', 'R') if side < 0 else ('R', 'L')
    k['foot' + A] = (stand['foot'][0], -1.5, -lift * .4); k['toe' + A] = 0 if q < 2 else -25; k['foot' + B] = other; k['toe' + B] = -28; k['knee' + B] = (-side * 11.8, -4.5, knee + 3.6)
    b = (-1.6, .2, 2.0, .8)[q]                                             # hands follow the body a little late
    parts = [shell_parts('cup', scale=KS, R=rot('y', rock * .8))]
    if a['move'] == 'reins':
        k.update(handL=(5.0, -12.4, -6.4 + b), handR=(-5.0, -16.0, -4.4 + b), eyes='happy', beak='open' if q in (0, 1) else 'closed')
        p, f = chick_parts(pos=(0, Y, rim + H), **k); return parts + p, [f]
    k.update(handL=(-1.0, -13.0, -4.4 + b), handR=(14.4, -1.5, 8.6 + b * .5), eyes='happy', beak='open')
    p, f = chick_parts(pos=(0, Y, rim + H), **k); hand = [w for w in p if w.group == 'wingR'][0].world((14.4, -1.5, 8.6 + b * .5))
    return parts + p + lasso(hand, i / 4, (4.6, Y, 27.4)), [f]

# --- the poses of the app (48 px) ---
POSES = {
    'idle': [('stand', 900, {}), ('breathe', 160, dict(squash=.965)), ('stand', 500, None), ('blink', 110, dict(eyes='blink')), ('stand', 260, None), ('look', 420, dict(face=(2, 0), crest=6)), ('stand', 200, None)],
    'jump': [('crouch', 110, dict(squash=.82, crest=18, eyes='happy', handL=(-13.4, -3, -8), handR=(13.4, -3, -8))), ('rise', 80, dict(z=2.0, squash=1.10, crest=-16, eyes='happy', beak='open', handL=(-13.6, -2, -7), handR=(13.6, -2, -7), air=1)),
             ('top', 130, dict(z=4.0, squash=1.02, crest=-4, eyes='happy', beak='open', handL=(-14, -2, 6), handR=(14, -2, 6), air=1)), ('fall', 80, dict(z=2.0, squash=1.05, crest=-18, eyes='happy', beak='open', handL=(-14.4, -2, 3), handR=(14.4, -2, 3), air=1)), ('crouch', 90, None), ('stand', 260, None)],
    'sleep': [('sleep1', 520, dict(sit=1, eyes='sleep', squash=.92, zz=0)), ('sleep2', 520, dict(sit=1, eyes='sleep', squash=.95, crest=4, zz=1)), ('sleep3', 620, dict(sit=1, eyes='sleep', squash=.98, crest=8, zz=2)), ('sleep4', 520, dict(sit=1, eyes='sleep', squash=.95, crest=6, zz=3))],
    'worry': [('worry1', 110, dict(eyes='worry', beak='worry', handL=(-3.0, -13, -4.2), handR=(3.4, -13.6, -4.2), brow=True, crest=34, squash=.95, drop=0)), ('worry2', 110, dict(eyes='worry', beak='worry', handL=(-3.0, -13, -4.2), handR=(3.4, -13.6, -4.2), brow=True, crest=38, squash=.95, x=1, drop=1)),
              ('worry3', 110, dict(eyes='worry', beak='worry', handL=(-3.0, -13, -4.2), handR=(3.4, -13.6, -4.2), brow=True, crest=34, squash=.95, drop=2)), ('worry4', 700, dict(eyes='blink', beak='worry', handL=(-3.0, -13, -4.2), handR=(3.4, -13.6, -4.2), brow=True, crest=44, squash=.92))],
    'nest': [('nest1', 700, dict(nest=1, eyes='down', beak='worry', lean=6, crest=20)), ('nest2', 420, dict(nest=1, eyes='down', face=(-2, 0), lean=6, roll=-4, crest=12, beak='worry')), ('nest3', 420, dict(nest=1, eyes='down', face=(2, 0), lean=6, roll=4, crest=30, beak='worry')), ('nest4', 120, dict(nest=1, eyes='blink', lean=6, crest=20, beak='worry'))],
    'sack': [('sack1', 110, dict(sack=1, step=-1, squash=.95, handL=(-11.6, -4, 11), handR=(11.6, -4, 11))), ('sack2', 110, dict(sack=1, step=0, z=0, squash=1.02, handL=(-11.6, -4, 11), handR=(11.6, -4, 11))),
             ('sack3', 110, dict(sack=1, step=1, squash=.95, handL=(-11.6, -4, 11), handR=(11.6, -4, 11))), ('sack4', 110, dict(sack=1, step=2, squash=1.02, handL=(-11.6, -4, 11), handR=(11.6, -4, 11)))],
    'wave': [('wave1', 130, dict(eyes='happy', beak='open', handR=(14.6, -2, 7.5), roll=-3)), ('wave2', 130, dict(eyes='happy', beak='open', handR=(17.4, -2, 3.6), roll=-3, crest=6)), ('wave1', 130, None), ('wave2', 130, None), ('stand', 700, None), ('blink', 110, None), ('stand', 200, None)],
}
def app_pose(g, a):
    A0 = a; a = dict(a); un = g.unit; K = .74; x, z = a.pop('x', 0), a.pop('z', 0); extra = []; marks = []; y = 0
    if a.pop('air', 0): a.update(footL=(-5.6, -2.5, -.6), footR=(5.6, -2.5, -.6), toeL=-35, toeR=-35)
    if a.pop('sit', 0): a.update(footL=(-6.4, -6.5, 1.0), footR=(6.4, -6.5, 1.0), toeL=30, toeR=30, body=(0, 0, -1.7), face=(0, -1), handL=(-11.5, -6.5, -5.4), handR=(11.5, -6.5, -5.4)); marks = [('z', a.pop('zz'))]
    if 'drop' in a: marks = [('drop', a.pop('drop'))]
    if a.pop('nest', 0): y = 9.5; z += 1.4; extra = nest((0, -1.0, 3.0), .78); a.update(handL=(-7.5, -11.5, -4.5), handR=(7.5, -11.5, -4.5))
    if a.pop('sack', 0):
        s = a.pop('step'); a.update(footL=(-4.6, -1.5, 0), footR=(4.6, -1.5, 0), roll=(-3, 0, 3, 0)[s + 1], body=((-.8, 0, .8, 0)[s + 1], 0, 0))
        if s == -1: a.update(footR=(5.2, -3.5, 3.2), toeR=-20)
        if s == 1: a.update(footL=(-5.2, -3.5, 3.2), toeL=-20)
        top = (25.2 if s in (0, 2) else 23.6) * K; extra = sack(((-.4, 0, .4, 0)[s + 1], -1.5, round((top + 2.2) / un) * un), rot('y', (-3, 0, 3, 0)[s + 1]), .74)
    p, f = chick_parts(scale=K, pos=(x * un, y, z), snap=un, **a)
    if extra and 'step' in A0: p = [q for q in p if not q.group.startswith('crest')]
    return extra + p, [f], marks

# --- the logo: the chick looking out of its egg, one wing up ---
def logo_pose(g, tiny=False):
    """tiny: the 16 to 32 px icons, which use the same drawing as the tray."""
    if tiny: return egg_pose(g, 'chick', g.unit > 1.4)
    wall(g); p, f = chick_parts(scale=.90, legs=False, snap=g.unit, grid='L', gap=3, knot=False, ear=3, face=(0, 0), pos=(0, 0, 3.4), handL=(-9.6, -9.4, -1.6), handR=(9.6, -9.4, -1.6), crest=6)
    return [shell_parts('cup')] + tucked(p), [f]
