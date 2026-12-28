"""Makes the images and audio of the demo (simple shapes made by code, with no licenses from others).
Usage: python3 make_assets.py   (needs Pillow, numpy and ffmpeg). Replace any file with your own."""
import os, subprocess, wave
import numpy as np
from PIL import Image, ImageDraw, ImageFilter

os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), "game"))
W, H = 1280, 720
rng = np.random.default_rng(7)

def sky(stops):
    ys = np.linspace(0, 1, H)
    rows = np.stack([np.interp(ys, [s[0] for s in stops], [s[1][c] for s in stops]) for c in range(3)], 1)
    return Image.fromarray(np.repeat(rows[:, None, :], W, 1).astype(np.uint8), "RGB").convert("RGBA")

def glow(im, xy, r, color):
    layer = Image.new("RGBA", im.size, (0, 0, 0, 0))
    ImageDraw.Draw(layer).ellipse((xy[0]-r, xy[1]-r, xy[0]+r, xy[1]+r), fill=color)
    im.alpha_composite(layer.filter(ImageFilter.GaussianBlur(r / 2)))

def cafe():
    im = sky([(0, (120, 76, 66)), (1, (176, 120, 92))]); d = ImageDraw.Draw(im)
    for x in (110, 760):
        view = sky([(0, (130, 186, 222)), (1, (250, 214, 170))]).crop((0, 0, 410, 330))
        im.paste(view, (x, 80))
        d.rectangle((x, 80, x+410, 410), outline=(74, 46, 40), width=16)
        d.line((x+205, 80, x+205, 410), fill=(74, 46, 40), width=10)
    for x in (320, 640, 960):
        d.line((x, 0, x, 70), fill=(50, 30, 28), width=5); d.pieslice((x-55, 45, x+55, 125), 180, 360, fill=(226, 160, 86))
        glow(im, (x, 110), 70, (255, 214, 140, 120))
    d = ImageDraw.Draw(im)
    d.rectangle((0, 560, W, H), fill=(96, 60, 46))
    for x in (90, 560, 1030):
        d.ellipse((x-20, 505, x+200, 560), fill=(202, 148, 104)); d.rectangle((x+80, 540, x+100, H), fill=(70, 42, 34))
        d.rounded_rectangle((x+55, 478, x+100, 525), 8, fill=(240, 232, 220))
    return im

def park():
    im = sky([(0, (112, 178, 232)), (0.6, (206, 232, 244)), (1, (206, 232, 244))])
    glow(im, (1080, 110), 90, (255, 244, 200, 230)); d = ImageDraw.Draw(im)
    d.ellipse((-300, 380, 760, 900), fill=(128, 178, 110)); d.ellipse((520, 400, 1600, 960), fill=(108, 162, 100))
    d.rectangle((0, 560, W, H), fill=(118, 170, 102))
    d.polygon([(560, 720), (640, 500), (690, 500), (860, 720)], fill=(216, 196, 156))
    for x, y, s in ((130, 330, 1.2), (330, 400, 0.8), (1010, 370, 1.0), (1180, 320, 1.3)):
        d.rectangle((x-12*s, y, x+12*s, y+200*s), fill=(112, 80, 56))
        for dx, dy, r in ((0, -40, 80), (-55, 10, 60), (55, 10, 60)):
            d.ellipse((x+(dx-r)*s, y+(dy-r)*s, x+(dx+r)*s, y+(dy+r)*s), fill=(72, 140, 92))
    return im

def rooftop(night):
    top = [(0, (18, 24, 58)), (0.7, (62, 50, 100)), (1, (62, 50, 100))] if night else \
          [(0, (84, 82, 160)), (0.45, (232, 130, 130)), (0.75, (255, 196, 120)), (1, (255, 196, 120))]
    im = sky(top); d = ImageDraw.Draw(im)
    if night:
        for _ in range(160):
            x, y = rng.integers(0, W), rng.integers(0, 330); d.ellipse((x, y, x+2, y+2), fill=(255, 255, 240))
        glow(im, (980, 140), 70, (235, 238, 255, 190))
    else:
        glow(im, (640, 430), 150, (255, 226, 150, 235))
    d = ImageDraw.Draw(im); x = 0
    while x < W:
        w, h = int(rng.integers(70, 150)), int(rng.integers(90, 260))
        d.rectangle((x, 560-h, x+w, 560), fill=(22, 20, 46) if night else (94, 62, 98))
        for wx in range(x+12, x+w-12, 24):
            for wy in range(560-h+14, 540, 30):
                if rng.random() < (0.35 if night else 0.12):
                    d.rectangle((wx, wy, wx+9, wy+13), fill=(255, 214, 120))
        x += w + 6
    d.rectangle((0, 560, W, H), fill=(52, 44, 66))
    d.line((0, 500, W, 500), fill=(30, 26, 40), width=14)
    for x in range(20, W, 90):
        d.line((x, 500, x, 600), fill=(30, 26, 40), width=8)
    return im

def person(hair, shirt, mood, long_hair):
    S = 2; im = Image.new("RGBA", (420*S, 660*S), (0, 0, 0, 0)); d = ImageDraw.Draw(im)
    def box(*c): return tuple(v*S for v in c)
    skin, ink = (246, 206, 176), (52, 34, 44)
    if long_hair: d.rounded_rectangle(box(95, 60, 325, 390), 110*S, fill=hair)
    d.rounded_rectangle(box(70, 320, 350, 760), 120*S, fill=shirt)
    d.rectangle(box(182, 270, 238, 350), fill=skin); d.polygon([box(182, 330), box(210, 372), box(238, 330)], fill=skin)
    d.ellipse(box(110, 80, 310, 310), fill=skin)
    d.chord(box(102, 58, 318, 250), 180, 360, fill=hair)
    d.pieslice(box(96, 60, 262, 200), 150, 300, fill=hair)
    for ex in (168, 252):
        if mood == "happy":
            d.arc(box(ex-18, 180, ex+18, 214), 200, 340, fill=ink, width=6*S)
        else:
            d.ellipse(box(ex-10, 178, ex+10, 204 if mood == "surprised" else 198), fill=ink)
        brow = {"happy": (164, 160), "serious": (170, 162), "surprised": (152, 152)}[mood]
        inner = ex + (18 if ex < 210 else -18); outer = ex - (18 if ex < 210 else -18)
        d.line((*box(outer, brow[1]), *box(inner, brow[0])), fill=ink, width=5*S)
        d.ellipse(box(ex-30, 214, ex+2, 232) if ex < 210 else box(ex-2, 214, ex+30, 232), fill=(238, 158, 150))
    if mood == "happy": d.chord(box(178, 228, 242, 280), 0, 180, fill=(150, 62, 74))
    elif mood == "serious": d.line((*box(190, 256), *box(230, 256)), fill=(150, 62, 74), width=6*S)
    else: d.ellipse(box(196, 240, 224, 276), fill=(150, 62, 74))
    return im.resize((420, 660), Image.LANCZOS)

for name, im in (("bg_cafe", cafe()), ("bg_park", park()), ("bg_rooftop", rooftop(False)), ("bg_night", rooftop(True))):
    im.convert("RGB").save(f"images/{name}.png", optimize=True)
for mood in ("happy", "serious", "surprised"):
    person((92, 46, 62), (214, 92, 112), mood, True).save(f"images/vera_{mood}.png", optimize=True)
    person((40, 44, 70), (70, 126, 160), mood, False).save(f"images/nico_{mood}.png", optimize=True)

RATE = 22050
def save(name, data):
    pcm = (np.clip(data, -1, 1) * 32767).astype(np.int16)
    with wave.open("tmp.wav", "wb") as f:
        f.setnchannels(1); f.setsampwidth(2); f.setframerate(RATE); f.writeframes(pcm.tobytes())
    subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-i", "tmp.wav", "-c:a", "libvorbis", "-q:a", "3", f"audio/{name}.ogg"], check=True)
    os.remove("tmp.wav")

def note(midi, secs, attack, level):
    t = np.arange(int(RATE*secs)) / RATE; f = 440 * 2 ** ((midi-69) / 12)
    env = np.minimum(t/attack, 1) * np.minimum((secs-t) / (secs*0.4), 1)
    return level * env * (np.sin(2*np.pi*f*t) + 0.25*np.sin(4*np.pi*f*t))

def loop(name, chords, bar):
    out = np.zeros(int(RATE*bar*len(chords)))
    for i, chord in enumerate(chords):
        start = int(RATE*bar*i)
        for m in chord:
            n = note(m, bar, 0.5, 0.07); out[start:start+len(n)] += n
        for k, m in enumerate(chord + chord[::-1][1:3] + [chord[0]+12]):
            n = note(m+12, bar/6, 0.01, 0.11); s = start + int(RATE*bar/6*k); n = n[:len(out)-s]; out[s:s+len(n)] += n
    save(name, out)

loop("calm", [[60, 64, 67], [57, 60, 64], [53, 57, 60], [55, 59, 62]], 3.0)
loop("evening", [[57, 60, 64], [53, 57, 60], [48, 52, 55], [55, 59, 62]], 3.6)
t = np.arange(int(RATE*0.22)) / RATE
save("camera", rng.uniform(-1, 1, len(t)) * (np.exp(-t*70) + 0.7*np.exp(-np.abs(t-0.11)*90)) * 0.5)
print("Assets created in game/images and game/audio")
