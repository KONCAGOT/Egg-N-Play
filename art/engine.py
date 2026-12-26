"""Voxels to pixels. Blender (bpy, Workbench) draws the cubes with an exact orthographic camera and says which face
of which cube is under each pixel; numpy then gives every face ONE colour of its ramp. No blending ever happens."""
import math, os, sys, tempfile, atexit, shutil
import numpy as np
from PIL import Image
from voxel import MI, PAL, INK, EYES, BEAKS, V
TILT = .24                                   # how far depth climbs up and to the right on screen
_w, _v = np.linalg.eigh(np.array([[1 + TILT ** 2, TILT ** 2], [TILT ** 2, 1 + TILT ** 2]])); ROUND = np.eye(3); ROUND[np.ix_([0, 2], [0, 2])] = _v @ np.diag(np.sqrt(_w)) @ _v.T
FLAT = np.linalg.inv(ROUND)                   # with these a ball stays a circle on screen
LIGHT = V(-.55, -.62, .78); LIGHT = LIGHT / np.linalg.norm(LIGHT)
CUTS = (.93, .60, .10, -.34)                  # light needed for ramp colours 0, 1, 2, 3
PACK = os.path.join(tempfile.gettempdir(), f'egg_art_{os.getpid()}'); os.makedirs(PACK, exist_ok=True); atexit.register(shutil.rmtree, PACK, True)

class Grid:
    """px: frame size (w, h); s: pixels per cube; unit: art units per cube; ground: pixel rows under z = 0; d: pixels of depth per cube."""
    def __init__(g, w, h, s, unit, ground=1, cx=None, d=None, depth=17):
        g.w, g.h, g.s, g.unit, g.ground = w, h, s, unit, ground
        g.d = (0 if s == 1 else max(1, round(s * .36))) if d is None else d
        g.cx = w / 2 if cx is None else cx
        g.shear = TILT if g.d == 0 else 0.0
        g.dy = unit * (1.0 if g.d == 0 else (g.d / s) / TILT)           # depth of a cube, so that every size has the same view
        m = 2 if g.d == 0 else 8
        g.i0, g.i1 = -math.ceil(g.cx / s) - m, math.ceil((w - g.cx) / s) + m
        g.k0, g.k1 = -math.ceil(ground / s) - m, math.ceil((h - ground) / s) + m
        g.j0, g.j1 = -math.ceil(depth / g.dy), math.ceil(depth / g.dy)
        i, j, k = np.meshgrid(np.arange(g.i0, g.i1), np.arange(g.j0, g.j1), np.arange(g.k0, g.k1), indexing='ij')
        g.shape = i.shape; y = (j + .5) * g.dy
        g.P = np.stack([(i + .5) * unit - g.shear * y, y, (k + .5) * unit - g.shear * y], -1).reshape(-1, 3) @ ROUND
    def index(g, p):
        """Cube that holds each point."""
        q = p @ FLAT; y = q[:, 1]
        return np.floor((q[:, 0] + g.shear * y) / g.unit).astype(int) - g.i0, np.floor(y / g.dy).astype(int) - g.j0, np.floor((q[:, 2] + g.shear * y) / g.unit).astype(int) - g.k0

def voxelise(g, parts, faces=()):
    n = len(g.P); best = np.full(n, 0.0); pr = np.full(n, -99.0); mat = np.zeros(n, int); grp = np.full(n, -1); own = np.full(n, -1); names = []
    for t, p in enumerate(parts):
        if p.group not in names: names.append(p.group)
        d = p.dist(g.P); hit = d < 0
        win = hit & ((own < 0) | (p.front > pr) | ((p.front == pr) & (d < best)))
        ix = np.flatnonzero(win)
        if len(ix) == 0: continue
        best[ix] = d[ix]; pr[ix] = p.front; own[ix] = t; grp[ix] = names.index(p.group)
        mat[ix] = MI[p.mat] if isinstance(p.mat, str) else p.mat(p.local(g.P[ix]))
    nor = np.zeros((n, 3))
    for t, p in enumerate(parts):
        ix = np.flatnonzero(own == t)
        if len(ix) == 0: continue
        e = .35; Q = g.P[ix]; f = getattr(p, 'smooth', p.dist); G = np.stack([f(Q + V(*v)) - f(Q - V(*v)) for v in ((e, 0, 0), (0, e, 0), (0, 0, e))], 1)
        if hasattr(p, 'flip'): G[mat[ix] == p.flip] *= -1
        nor[ix] = G / (np.linalg.norm(G, axis=1, keepdims=True) + 1e-9)
    sh = g.shape; occ = (own >= 0).reshape(sh); mat = mat.reshape(sh); grp = grp.reshape(sh); nor = nor.reshape(sh + (3,)); own = own.reshape(sh); paint = np.zeros(sh, bool)
    for f in faces: paint_face(g, f, parts, occ, mat, grp, nor, own, names, paint)
    return occ, mat, grp, nor, names, paint

def paint_face(g, f, parts, occ, mat, grp, nor, own, names, paint):
    b = f['body']; k_ = 1 if g.d == 0 else 0
    width = 22.8 * f['scale'] / g.unit; size = 'L' if width >= 19 else 'M' if width >= 12.5 else 'S'
    size = f.get('grid') or size
    yaw = math.radians(f['yaw']); lx, lz = f['look']
    a = b.world((0, -9.2, 2.6)); a = (a + V(lx, 0, lz)) @ FLAT
    sh = g.shear if g.d == 0 else 0
    ic = round((a[0] + sh * a[1]) / g.unit) - g.i0; kc = round((a[2] + sh * a[1]) / g.unit) - g.k0
    ic += f['face'][0]; kc += f['face'][1]
    bi = names.index('body'); tb = parts.index(b)
    front = np.full((g.shape[0], g.shape[2]), -1)
    isb = own == tb; any_ = isb.any(1); front[any_] = isb.argmax(1)[any_]
    def put(cells):
        """Paints cells (i, k, material, cubes in front) on one flat plane, so the drawing is never bent by the body."""
        cells = [c for c in cells if 0 <= c[0] < g.shape[0] and 0 <= c[1] < g.shape[2]]; seen = [front[i, k] for i, k, _, _ in cells if front[i, k] >= 0]
        if not seen: return
        plane, back = min(seen), max(seen)
        for i, k, _, _ in cells:
            if front[i, k] < 0: front[i, k] = back; nor[i, back, k] = LIGHT * .5          # just past the edge of the head
        for i, k, ch, out in cells:
            m = M[ch]; j0 = max(0, plane - (out if g.d else 0)); base = nor[i, front[i, k], k].copy(); sl = slice(j0, front[i, k] + 1)
            occ[i, sl, k] = True; mat[i, sl, k] = MI[m]; grp[i, sl, k] = bi; paint[i, sl, k] = ch in 'KW'
            nor[i, sl, k] = V(.7, .1, -.7) if ch == 'b' else base
    M = {'K': 'ink', 'W': 'white', 'T': 'tongue', 'C': 'cheek', 'B': 'beak', 'b': 'beak'}
    gap = f.get('gap') or {'L': 4, 'M': 3, 'S': 2}[size]
    eye = EYES[size][f['eyes']]; w = len(eye[0]); top = {'L': 3, 'M': 2, 'S': 1}[size]; squeeze = round(math.sin(yaw) * 2)
    grow = (w - 2) // 2 if size == 'L' else (w - 2 if size == 'M' else 0)
    for side in (-1, 1):
        x0 = ic - gap - w + grow if side < 0 else ic + gap - grow
        put([(x0 + q, kc + top - r, ch, 0) for r, row in enumerate(eye) for q, ch in enumerate(row) if ch != '.'])
        if f.get('brow') and size == 'L':                       # worried brows rise towards the middle
            put([((ic - gap - w + q if side < 0 else ic + gap + w - 1 - q) + (grow if side < 0 else -grow), kc + top + 2 + (q > 0), 'K', 0) for q in range(3)])
        if f['cheeks'] and size != 'S':
            c0 = ic + (-gap - w - 1 if side < 0 else gap + w - 1) + (grow if side < 0 else -grow); kk = kc + top - len(eye)
            put([(c0 + q, kk, 'C', 0) for q in range(2)])
    bk = BEAKS[size][f['beak']]; bw = len(bk[0]); x0 = ic - bw // 2; k0 = kc - (0 if size != 'S' else 0)
    put([(x0 + q, k0 - r, ch, 2 if 0 < q < bw - 1 else 1) for r, row in enumerate(bk) for q, ch in enumerate(row) if ch != '.'])
    f['screen'] = (ic + g.i0, kc + g.k0)

# ------------------------------------------------------------------ Blender
_bpy = None
def blender(w, h):
    global _bpy
    if _bpy is None:
        fd = os.dup(2); null = os.open(os.devnull, os.O_WRONLY); os.dup2(null, 2); import bpy; os.dup2(fd, 2); _bpy = bpy
        bpy.ops.wm.read_factory_settings(use_empty=True); sc = bpy.context.scene
        sc.render.engine = 'BLENDER_WORKBENCH'; sc.display.render_aa = 'OFF'; d = sc.display.shading; d.light = 'FLAT'; d.color_type = 'VERTEX'; d.show_backface_culling = False
        for a in ('show_cavity', 'show_shadows', 'show_object_outline', 'show_specular_highlight'): setattr(d, a, False)
        sc.view_settings.view_transform = 'Raw'; sc.render.film_transparent = True; sc.render.image_settings.file_format = 'PNG'; sc.render.image_settings.color_mode = 'RGBA'; sc.render.dither_intensity = 0
        cam = bpy.data.cameras.new('cam'); cam.type = 'ORTHO'; cam.clip_end = 9000; ob = bpy.data.objects.new('cam', cam); sc.collection.objects.link(ob); sc.camera = ob
        ob.location = (0, -4000, 0); ob.rotation_euler = (math.pi / 2, 0, 0)
    sc = _bpy.context.scene; sc.render.resolution_x, sc.render.resolution_y = w, h; sc.camera.data.ortho_scale = max(w, h); return _bpy, sc

def face_buffer(g, quads):
    """quads: (n, 4, 3) corners in pixels. Returns the index of the quad seen by each pixel, or -1."""
    bpy, sc = blender(g.w, g.h); n = len(quads)
    me = bpy.data.meshes.new('cubes'); me.vertices.add(n * 4); me.vertices.foreach_set('co', quads.astype(np.float32).ravel())
    me.loops.add(n * 4); me.loops.foreach_set('vertex_index', np.arange(n * 4, dtype=np.int32)); me.polygons.add(n); me.polygons.foreach_set('loop_start', np.arange(n, dtype=np.int32) * 4)
    ids = np.arange(1, n + 1); col = np.stack([ids & 255, (ids >> 8) & 255, (ids >> 16) & 255, np.full(n, 255)], 1) / 255.0
    at = me.color_attributes.new('id', 'FLOAT_COLOR', 'CORNER'); at.data.foreach_set('color', np.repeat(col, 4, 0).astype(np.float32).ravel()); me.color_attributes.active_color = at
    me.update(calc_edges=True); ob = bpy.data.objects.new('cubes', me); sc.collection.objects.link(ob)
    path = os.path.join(PACK, 'f.png'); sc.render.filepath = path
    sys.stdout.flush(); fd, fe = os.dup(1), os.dup(2); null = os.open(os.devnull, os.O_WRONLY); os.dup2(null, 1); os.dup2(null, 2)
    try: bpy.ops.render.render(write_still=True)
    finally: sys.stdout.flush(); os.dup2(fd, 1); os.dup2(fe, 2); [os.close(x) for x in (fd, fe, null)]
    bpy.data.objects.remove(ob); bpy.data.meshes.remove(me)
    a = np.array(Image.open(path).convert('RGBA')).astype(int); idx = a[..., 0] + (a[..., 1] << 8) + (a[..., 2] << 16) - 1
    return np.where(a[..., 3] > 127, idx, -1)

# ------------------------------------------------------------------ picture
def box(a, r):
    for ax in range(3):
        c = np.cumsum(np.pad(a, [(r + 1, r) if x == ax else (0, 0) for x in range(3)]), axis=ax); n = a.shape[ax]
        a = np.take(c, np.arange(n) + 2 * r + 1, ax) - np.take(c, np.arange(n), ax)
    return a / (2 * r + 1) ** 3

def draw(g, parts, faces=(), outline=True, inner=True):
    """Returns an RGBA picture with only palette colours and alpha 0 or 255."""
    occ, mat, grp, nor, names, paint = voxelise(g, parts, faces)
    pad = np.pad(occ, 1); up = ~pad[1:-1, 1:-1, 2:] & occ; right = ~pad[2:, 1:-1, 1:-1] & occ; front = ~pad[1:-1, :-2, 1:-1] & occ
    s, d = g.s, g.d; Q = []; F = []
    kinds = ((front, 0),) if d == 0 else ((front, 0), (up, 1), (right, 2))
    for m, kind in kinds:
        i, j, k = np.nonzero(m)
        x = (i + g.i0) * s + (j + g.j0) * d + g.cx - g.w / 2; z = (k + g.k0) * s + (j + g.j0) * d + g.ground - g.h / 2; y = (j + 0.0) * 4
        o = np.zeros_like(x)
        if kind == 0: c = [(x, y, z), (x + s, y, z), (x + s, y, z + s), (x, y, z + s)]
        elif kind == 1: c = [(x, y, z + s), (x + s, y, z + s), (x + s + d, y + 4, z + s + d), (x + d, y + 4, z + s + d)]
        else: c = [(x + s, y, z), (x + s + d, y + 4, z + d), (x + s + d, y + 4, z + s + d), (x + s, y, z + s)]
        Q.append(np.stack([np.stack(np.broadcast_arrays(*p), -1) for p in c], 1)); F.append(np.stack([i, j, k, np.full(len(i), kind)], 1))
    Q, F = np.concatenate(Q), np.concatenate(F); buf = face_buffer(g, Q)
    seen = np.unique(buf[buf >= 0]); f = F[seen]; vi, inv = np.unique(f[:, :3], axis=0, return_inverse=True); i, j, k = vi.T
    n = nor[i, j, k]; lit = n @ LIGHT
    P = g.P.reshape(g.shape + (3,))[i, j, k]
    def solid(p):
        a, b, c = g.index(p)
        ok = (a >= 0) & (a < g.shape[0]) & (b >= 0) & (b < g.shape[1]) & (c >= 0) & (c < g.shape[2]); r = np.zeros(len(p), bool); r[ok] = occ[a[ok], b[ok], c[ok]]; return r
    step = max(g.unit, .8); dark = np.zeros(len(vi), bool)
    for t in range(2, 24): dark |= solid(P + n * step * 1.4 + LIGHT * step * t * .85)
    dark &= lit > .1
    dens = box(occ.astype(float), max(1, round(2.2 / g.unit))); near = P + n * 2.0
    a, b, c = (np.clip(q, 0, n_ - 1) for q, n_ in zip(g.index(near), g.shape))
    ao = np.clip(dens[a, b, c] - .30, 0, 1)
    v = lit - .42 * dark - 1.0 * ao
    face = f[:, 3]; vv = v[inv.ravel()] + np.where(face == 1, .26, np.where(face == 2, -.30, 0))
    tone = sum((vv < q).astype(int) for q in CUTS)
    if g.unit > 1.5: tone = np.where(np.isin(mat[i, j, k][inv.ravel()], (MI['ear'], MI['green'])), np.minimum(tone, 1), tone)      # small accents stay bright
    mats = mat[i, j, k][inv.ravel()]; mats = np.where(paint[i, j, k][inv.ravel()] & (face > 0), MI['down'], mats)   # eyes are flat paint, their sides are feathers
    rgb = PAL[mats, tone]
    ref = np.zeros(len(Q), int); ref[seen] = np.arange(len(seen)); m = buf >= 0; r = ref[np.where(m, buf, 0)]
    img = np.zeros((g.h, g.w, 4), np.uint8); img[m, :3] = rgb[r][m]; img[m, 3] = 255
    G = np.where(m, grp[i, j, k][inv.ravel()][r], -1); D = np.where(m, (P[:, 1])[inv.ravel()][r], 99); Mt = np.where(m, mats[r], -1); T = np.where(m, tone[r], 0)
    bod, sca = (names.index(q) if q in names else -9 for q in ('body', 'scarf'))
    if inner:                                                  # between two parts, the one behind gets a dark line
        for dy, dx in ((0, 1), (0, -1), (1, 0), (-1, 0)):
            G2 = np.full_like(G, -1); D2 = np.full_like(D, 99.0); ys = slice(max(0, dy), g.h + min(0, dy)); yt = slice(max(0, -dy), g.h + min(0, -dy)); xs = slice(max(0, dx), g.w + min(0, dx)); xt = slice(max(0, -dx), g.w + min(0, -dx))
            G2[yt, xt] = G[ys, xs]; D2[yt, xt] = D[ys, xs]
            e = m & ~((G == bod) & (G2 == sca)) & (G2 >= 0) & (G2 != G) & (D > D2 + .9) & (Mt != MI['ink']) & (Mt != MI['white'])
            img[e, :3] = PAL[Mt[e], 4]
    if s == 1:                                                 # no lonely pixels on the edge
        q = np.pad(m, 1); n4 = q[:-2, 1:-1].astype(int) + q[2:, 1:-1] + q[1:-1, :-2] + q[1:-1, 2:]; img[m & (n4 < 2)] = 0
    im = Image.fromarray(img)
    for _ in range(int(outline)): im = ink_line(im)
    return im

def ink_line(im):
    a = np.array(im); m = a[..., 3] > 0; p = np.pad(m, 1); near = p[:-2, 1:-1] | p[2:, 1:-1] | p[1:-1, :-2] | p[1:-1, 2:]
    a[near & ~m] = INK + (255,); return Image.fromarray(a)
