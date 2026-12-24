"""生成 KURISUcad 的应用图标：与 KURISUpdf 同一套 Amadeus 徽记语言。

底色与 KURISUpdf 保持一致：
  19×19、圆角 6px、linear-gradient(135deg, #e0919c, #3ed9c5)。
KURISUcad 的图案是略靠左的 Constantia Bold Italic A（带书写倾斜的学术衬线体，
贴合 Makise Kurisu 的研究者气质），右下角放 CAD 三个字母（Consolas Bold），
全部纯白、无阴影无描边效果，和 KURISUpdf 的白色粗体 A 排在一起属于同一系列。

输出：
  assets/icon_16.png … icon_256.png   按尺寸预渲染，界面按实际像素挑一张（清晰）
  assets/icon.png                     256×256（窗口图标，编进 exe）
  assets/icon.ico                     多尺寸（exe 资源 / 快捷方式）
  assets/_icon_preview.png            尺寸预览图
  docs/img/icon.png                   README 顶部徽记

用法：python assets/make_app_icon.py
"""

import io
import os
import struct

from PIL import Image, ImageDraw, ImageFont

# 与 KURISUpdf 完全一致的两个品牌色：领带绯红 → Amadeus 青绿
C_START = (224, 145, 156)  # #e0919c
C_END = (62, 217, 197)     # #3ed9c5

SS = 16                    # 每档超采样倍数
RADIUS_RATIO = 6 / 19      # 皮肤的 6px / 19px
SIZES = [16, 24, 32, 48, 64, 96, 128, 256]

# 艺术体 A / CAD 字体（按顺序降级，Windows 自带）
A_FONT_CANDIDATES = [
    r"C:\Windows\Fonts\constanz.ttf",    # Constantia Bold Italic：学术衬线 + 轻微书写倾斜
    r"C:\Windows\Fonts\georgiaz.ttf",
    r"C:\Windows\Fonts\georgiai.ttf",
]
CAD_FONT_CANDIDATES = [
    r"C:\Windows\Fonts\consolab.ttf",   # Consolas Bold（与 KURISUpdf 的字母同字体）
    r"C:\Windows\Fonts\arialbd.ttf",
    r"C:\Windows\Fonts\segoeuib.ttf",
]

_font_cache = {}


def find_font_file(candidates):
    for path in candidates:
        if os.path.exists(path):
            return path
    raise FileNotFoundError("找不到可用字体：" + ", ".join(candidates))


def load_font(path, px):
    key = (path, px)
    if key not in _font_cache:
        _font_cache[key] = ImageFont.truetype(path, px)
    return _font_cache[key]


def gradient(size):
    """135° 线性渐变：左上 #e0919c → 右下 #3ed9c5（与 KURISUpdf 相同）。"""
    img = Image.new("RGB", (size, size))
    px = img.load()
    denom = 2.0 * (size - 1) if size > 1 else 1.0
    for y in range(size):
        for x in range(size):
            t = (x + y) / denom
            px[x, y] = (
                int(round(C_START[0] + (C_END[0] - C_START[0]) * t)),
                int(round(C_START[1] + (C_END[1] - C_START[1]) * t)),
                int(round(C_START[2] + (C_END[2] - C_START[2]) * t)),
            )
    return img


def premultiplied_resize(img, size):
    """按预乘 alpha 缩放 RGBA，避免半透明边缘发黑/发灰。"""
    if img.size == (size, size):
        return img.copy()
    w, h = img.size
    pre = Image.new("RGBA", img.size, (0, 0, 0, 0))
    spx = img.load()
    ppx = pre.load()
    for y in range(h):
        for x in range(w):
            r, g, b, a = spx[x, y]
            if a:
                f = a / 255.0
                ppx[x, y] = (int(r * f), int(g * f), int(b * f), a)
    small = pre.resize((size, size), Image.LANCZOS)
    kpx = small.load()
    out = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    opx = out.load()
    for y in range(size):
        for x in range(size):
            r, g, b, a = kpx[x, y]
            if a == 0:
                opx[x, y] = (0, 0, 0, 0)
            else:
                f = 255.0 / a
                opx[x, y] = (
                    min(255, int(round(r * f))),
                    min(255, int(round(g * f))),
                    min(255, int(round(b * f))),
                    a,
                )
    return out


def bleed_edges(img):
    """把半透明边缘像素的 RGB 换成邻近不透明像素的颜色（alpha 保持不变）。"""
    w, h = img.size
    src = img.load()
    out = img.copy()
    dst = out.load()
    for y in range(h):
        for x in range(w):
            a = src[x, y][3]
            if a == 0 or a >= 250:
                continue
            acc = [0, 0, 0]
            n = 0
            for dy in (-1, 0, 1):
                for dx in (-1, 0, 1):
                    nx, ny = x + dx, y + dy
                    if 0 <= nx < w and 0 <= ny < h:
                        r, g, b, na = src[nx, ny]
                        if na >= 250:
                            acc[0] += r
                            acc[1] += g
                            acc[2] += b
                            n += 1
            if n:
                dst[x, y] = (acc[0] // n, acc[1] // n, acc[2] // n, a)
    return out


def write_ico(path, frames, sizes):
    """自己拼 ICO：每档塞独立 PNG，保留 16/24/32 的预渲染清晰度。"""
    blobs = []
    for s in sizes:
        buf = io.BytesIO()
        frames[s].save(buf, "PNG", optimize=True)
        blobs.append(buf.getvalue())

    header = struct.pack("<HHH", 0, 1, len(sizes))
    offset = 6 + 16 * len(sizes)
    entries = b""
    for s, blob in zip(sizes, blobs):
        wh = 0 if s >= 256 else s
        entries += struct.pack("<BBBBHHII", wh, wh, 0, 0, 1, 32, len(blob), offset)
        offset += len(blob)

    with open(path, "wb") as f:
        f.write(header + entries + b"".join(blobs))


def _ink_bbox(font, text, stroke=0):
    tmp = Image.new("L", (256, 256), 0)
    d = ImageDraw.Draw(tmp)
    d.text((0, 0), text, font=font, fill=255, stroke_width=stroke, stroke_fill=255)
    return tmp.getbbox()


def _measure_text(font, text, stroke=0):
    # 用足够大的画布取真实墨迹框
    tmp = Image.new("L", (4096, 1024), 0)
    d = ImageDraw.Draw(tmp)
    d.text((0, 0), text, font=font, fill=255, stroke_width=stroke, stroke_fill=255)
    return tmp.getbbox()


def render(size):
    big = size * SS
    grad = gradient(big).convert("RGBA")

    mask_big = Image.new("L", (big, big), 0)
    ImageDraw.Draw(mask_big).rounded_rectangle(
        [0, 0, big - 1, big - 1], radius=int(round(big * RADIUS_RATIO)), fill=255
    )

    icon_big = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    icon_big.paste(grad, (0, 0), mask_big)

    draw = ImageDraw.Draw(icon_big)

    # 花体 A：略靠左，按墨迹盒缩放并居中
    a_font_path = find_font_file(A_FONT_CANDIDATES)
    a_center = (0.35, 0.40)
    a_max_h = 0.52
    a_max_w = 0.46
    a_stroke = max(1, int(round(big * 0.006)))
    font_size = int(big * a_max_h * 1.5)
    while True:
        a_font = load_font(a_font_path, font_size)
        bb = _measure_text(a_font, "A", stroke=a_stroke)
        gw, gh = bb[2] - bb[0], bb[3] - bb[1]
        if gw <= big * a_max_w and gh <= big * a_max_h:
            break
        font_size = int(font_size * 0.96)
        if font_size < 10:
            break
    tx = big * a_center[0] - gw / 2 - bb[0]
    ty = big * a_center[1] - gh / 2 - bb[1]
    draw.text(
        (tx, ty),
        "A",
        font=a_font,
        fill=(255, 255, 255, 255),
        stroke_width=a_stroke,
        stroke_fill=(255, 255, 255, 255),
    )

    # CAD：右下角，与 A 留出呼吸空间；Consolas Bold 自动带等宽字距
    cad_font_path = find_font_file(CAD_FONT_CANDIDATES)
    cad_font = load_font(cad_font_path, int(round(big * 0.14)))
    cad_center = (0.72, 0.73)
    tracking = big * 0.012
    chars = "CAD"
    boxes = []
    for ch in chars:
        b = _measure_text(cad_font, ch)
        boxes.append((b, b[2] - b[0]))
    total_w = sum(w for _, w in boxes) + tracking * (len(chars) - 1)
    full_bb = _measure_text(cad_font, chars)
    baseline_y = big * cad_center[1] - (full_bb[1] + full_bb[3]) / 2
    x = big * cad_center[0] - total_w / 2
    for ch, (b, w) in zip(chars, boxes):
        draw.text((x - b[0], baseline_y), ch, font=cad_font, fill=(255, 255, 255, 255))
        x += w + tracking

    return bleed_edges(premultiplied_resize(icon_big, size))


def make_preview(frames, path):
    w, h = 1120, 590
    canvas = Image.new("RGB", (w, h), (238, 232, 224))
    d = ImageDraw.Draw(canvas)
    label_font = ImageFont.truetype(r"C:\Windows\Fonts\segoeui.ttf", 18)
    big = frames[256]
    canvas.paste(big, (36, 36), big)
    d.text((36, 306), "256", font=label_font, fill=(90, 70, 55))
    x = 340
    for s in [128, 96, 64, 48, 32, 24, 16]:
        im = frames[s]
        canvas.paste(im, (x, 36 + (128 - s) // 2), im)
        d.text((x, 180), str(s), font=label_font, fill=(90, 70, 55))
        x += max(70, s + 28)
    d.rectangle([0, 350, w, h], fill=(38, 40, 46))
    x = 36
    for s in [128, 96, 64, 48, 32, 24, 16]:
        im = frames[s]
        canvas.paste(im, (x, 380 + (128 - s) // 2), im)
        d.text((x, 540), str(s), font=label_font, fill=(190, 185, 178))
        x += max(70, s + 28)
    canvas.save(path)


def main():
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    assets = os.path.join(root, "assets")
    os.makedirs(assets, exist_ok=True)

    frames = {}
    for s in SIZES:
        im = render(s)
        frames[s] = im
        im.save(os.path.join(assets, f"icon_{s}.png"), "PNG", optimize=True)

    frames[256].save(os.path.join(assets, "icon.png"), "PNG", optimize=True)
    write_ico(os.path.join(assets, "icon.ico"), frames, SIZES)
    make_preview(frames, os.path.join(assets, "_icon_preview.png"))

    docs_img = os.path.join(root, "docs", "img")
    os.makedirs(docs_img, exist_ok=True)
    frames[256].save(os.path.join(docs_img, "icon.png"), "PNG", optimize=True)
    print("已生成 KURISUcad 图标：", ", ".join(f"icon_{s}.png" for s in SIZES))


if __name__ == "__main__":
    main()
