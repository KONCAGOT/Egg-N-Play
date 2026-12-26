"""Draws the start card with the app's name: one for every language, and one for each language that changes the name.
Also the credit whose letters jump under it: one picture of each letter, and where it goes. Usage: python3 art/names.py"""
import json, pathlib, tempfile
from fontTools.ttLib import TTFont
from PIL import Image, ImageDraw, ImageFont
ROOT = pathlib.Path(__file__).resolve().parent.parent
EDGE, SKY, TEXT, SHADOW = (43, 34, 48), (61, 74, 120), (255, 246, 220), (59, 42, 36)
W, H, CREDIT = 360, 356, [('Produced by', (217, 226, 255)), ('KONCAGOT STUDIOS', (255, 213, 74))]
with tempfile.TemporaryDirectory() as tmp:
    names = {f.stem: json.loads(f.read_text(encoding='utf8'))['app'] for f in (ROOT / 'locales').glob('*.json')}
    for lang, name in [('', names['en'])] + [(f'-{l}', n) for l, n in names.items() if n != names['en']]:
        family, size = 'jersey-15', 30
        font = TTFont(ROOT / f'node_modules/@fontsource/{family}/files/{family}-latin-400-normal.woff2'); font.flavor = None; ttf = f'{tmp}/{family}.ttf'; font.save(ttf)
        missing = [c for c in name if ord(c) not in font.getBestCmap()]; assert not missing, (lang, missing)
        card = Image.new('RGB', (W, H), EDGE); d = ImageDraw.Draw(card); d.rectangle((3, 3, W - 4, H - 4), fill=SKY); d.fontmode = '1'  # hard dots, no smoothing
        pen = ImageFont.truetype(ttf, size); l, t, r, b = d.textbbox((0, 0), name, font=pen); x, y = (W - (r - l)) // 2 - l, 259 - (t + b) // 2
        assert r - l < 330, (lang, r - l)
        d.text((x + 2, y + 2), name, font=pen, fill=SHADOW); d.text((x, y), name, font=pen, fill=TEXT); card.save(ROOT / f'assets/inicio-fondo{lang}.png')
    # The letters of the credit, side by side. Each one is [x in the picture, width, x on the card, y on the card].
    cells = []; top = {0: 285, 1: 315}
    for row, (text, colour) in enumerate(CREDIT):
        left = (W - round(pen.getlength(text))) // 2 // 2 * 2; cap = pen.getbbox('H')[1]
        for i, c in enumerate(text):
            if c == ' ': continue
            cell = Image.new('RGBA', (40, 28)); d = ImageDraw.Draw(cell); d.fontmode = '1'
            for o, col in ((2, SHADOW), (0, colour)): d.text((6 + o, o - cap), c, font=pen, fill=col + (255,))
            l, _, r, _ = cell.getbbox(); cells.append((cell.crop((l, 0, r, 28)), left + round(pen.getlength(text[:i]) / 2) * 2 + l - 6, top[row]))
    atlas = Image.new('RGBA', (sum(c.width for c, _, _ in cells), 28)); x, letters = 0, []
    for c, dx, dy in cells: atlas.paste(c, (x, 0)); letters.append([x, c.width, dx, dy]); x += c.width
    atlas.save(ROOT / 'assets/firma.png'); (ROOT / 'assets/firma.json').write_text(json.dumps(letters))
