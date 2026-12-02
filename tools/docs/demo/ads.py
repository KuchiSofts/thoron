# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""The ads of the demo news page: what the ad hosts answer when Thoron adblock lets them through.

Every product, offer and name is made up. The pictures are drawn here at twice their size, so they stay sharp
in a recording made at a device scale of 2.
"""
from io import BytesIO
from pathlib import Path

FONTS = Path("C:/Windows/Fonts")
SIZES = {"728x90": (728, 90), "300x250": (300, 250), "640x120": (640, 120), "sticky": (1000, 64),
         "overlay": (420, 300)}
PIXEL = (b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00"
         b"\x01\x00\x01\x00\x00\x02\x02D\x01\x00;")


def _font(size: int, bold: bool = True):
    from PIL import ImageFont
    for name in (("segoeuib.ttf", "arialbd.ttf") if bold else ("segoeui.ttf", "arial.ttf")):
        if (FONTS / name).is_file():
            return ImageFont.truetype(str(FONTS / name), size)
    return ImageFont.load_default(size)


def _gradient(size: tuple[int, int], left: tuple, right: tuple):
    from PIL import Image
    w, h = size
    band = Image.new("RGB", (w, 1))
    band.putdata([tuple(int(a + (b - a) * x / max(1, w - 1)) for a, b in zip(left, right)) for x in range(w)])
    return band.resize((w, h))


def _button(draw, box, text, fill, ink, scale):
    draw.rounded_rectangle(box, radius=int(8 * scale), fill=fill)
    font = _font(int(15 * scale))
    l, t, r, b = draw.textbbox((0, 0), text, font=font)
    x = (box[0] + box[2] - (r - l)) / 2 - l
    y = (box[1] + box[3] - (b - t)) / 2 - t
    draw.text((x, y), text, font=font, fill=ink)


def _tag(draw, scale):
    draw.rounded_rectangle((6 * scale, 6 * scale, 30 * scale, 22 * scale), radius=int(3 * scale), fill=(0, 0, 0, 140))
    draw.text((10 * scale, 6.5 * scale), "Ad", font=_font(int(11 * scale)), fill="white")


def creative(kind: str, scale: int = 2) -> bytes:
    """One ad picture as PNG bytes."""
    from PIL import Image, ImageDraw
    w, h = (v * scale for v in SIZES[kind])
    s = scale
    if kind == "728x90":
        img = _gradient((w, h), (255, 94, 58), (255, 42, 104))
        d = ImageDraw.Draw(img, "RGBA")
        d.text((48 * s, 14 * s), "SUMMER MEGA SALE", font=_font(30 * s), fill="white")
        d.text((48 * s, 52 * s), "Up to 70% off everything. Today only.", font=_font(16 * s, False), fill="white")
        _button(d, (560 * s, 24 * s, 690 * s, 66 * s), "Shop now", "white", (220, 38, 38), s)
    elif kind == "300x250":
        img = _gradient((w, h), (79, 70, 229), (147, 51, 234))
        d = ImageDraw.Draw(img, "RGBA")
        d.ellipse((182 * s, 26 * s, 282 * s, 126 * s), fill=(255, 255, 255, 60))
        d.ellipse((204 * s, 48 * s, 260 * s, 104 * s), fill=(255, 255, 255, 120))
        d.text((22 * s, 40 * s), "Nova X1", font=_font(30 * s), fill="white")
        d.text((22 * s, 82 * s), "Wireless sound.", font=_font(16 * s, False), fill="white")
        d.text((22 * s, 142 * s), "$19.99", font=_font(34 * s), fill=(253, 224, 71))
        _button(d, (22 * s, 196 * s, 172 * s, 232 * s), "Buy now", "white", (79, 70, 229), s)
    elif kind == "640x120":
        img = _gradient((w, h), (250, 204, 21), (251, 146, 60))
        d = ImageDraw.Draw(img, "RGBA")
        d.text((28 * s, 22 * s), "Is your PC running slow?", font=_font(26 * s), fill=(28, 25, 23))
        d.text((28 * s, 66 * s), "Speed it up in one click. Free scan!", font=_font(16 * s, False), fill=(28, 25, 23))
        _button(d, (470 * s, 38 * s, 612 * s, 82 * s), "Scan now", (220, 38, 38), "white", s)
    elif kind == "sticky":
        img = _gradient((w, h), (17, 24, 39), (55, 65, 81))
        d = ImageDraw.Draw(img, "RGBA")
        d.text((70 * s, 18 * s), "Flash deal: smart watch for $9. Ends in 09:58", font=_font(20 * s), fill="white")
        _button(d, (760 * s, 13 * s, 900 * s, 51 * s), "Get it now", (34, 197, 94), "white", s)
    else:  # overlay
        img = Image.new("RGB", (w, h), "white")
        d = ImageDraw.Draw(img, "RGBA")
        d.rectangle((0, 0, w, 96 * s), fill=(236, 72, 153))
        d.text((32 * s, 26 * s), "Congratulations!", font=_font(30 * s), fill="white")
        d.text((32 * s, 120 * s), "You have been selected", font=_font(20 * s), fill=(31, 41, 55))
        d.text((32 * s, 150 * s), "for a free gift card.", font=_font(20 * s), fill=(31, 41, 55))
        _button(d, (32 * s, 214 * s, 388 * s, 262 * s), "Claim my gift", (236, 72, 153), "white", s)
    if kind != "overlay":
        _tag(ImageDraw.Draw(img, "RGBA"), s)
    out = BytesIO()
    img.save(out, "PNG", optimize=True)
    return out.getvalue()


def frame_page(kind: str) -> str:
    """The page an ad frame shows: its picture, filling the frame."""
    return ("<!doctype html><html><body style='margin:0'>"
            f"<img src='/creative/{kind}.png' style='width:100%;height:100%;display:block;object-fit:cover'>"
            "</body></html>")


STICKY_JS = """
(() => {
  const bar = document.createElement('div');
  bar.style.cssText = 'position:fixed;left:0;right:0;bottom:0;height:64px;z-index:9;box-shadow:0 -4px 16px #0004;' +
      'background:#111827 url(https://static.criteo.com/creative/sticky.png) center/auto 64px no-repeat';
  document.body.append(bar);
})();
"""

OVERLAY_JS = """
setTimeout(() => {
  const dim = document.createElement('div');
  dim.style.cssText = 'position:fixed;inset:0;background:#0009;z-index:10;display:grid;place-items:center';
  const box = document.createElement('img');
  box.src = 'https://acdn.adnxs.com/creative/overlay.png';
  box.style.cssText = 'width:420px;height:300px;border-radius:14px;box-shadow:0 20px 60px #0007';
  dim.append(box);
  document.body.append(dim);
}, 600);
"""
