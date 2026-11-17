"""Renders the OpenDesk logo (assets/brand/opendesk-icon.svg) into the raster files the app needs:

    assets/icon-256.png   window icon, sidebar logo, macOS icon source
    assets/opendesk.ico   Windows executable icon (16, 32, 48, 256)
    assets/tray-32.rgba   raw RGBA for the tray icon

It understands only the SVG subset the logo uses (paths made of M/L/C/Z, circle, line, polyline, polygon,
rect, one linear gradient, flat fills and strokes). Needs Pillow:  pip install pillow
Run from anywhere:  python scripts/gen_icons.py
"""
import io
import os
import re
import struct
import xml.etree.ElementTree as ET

from PIL import Image, ImageDraw

HERE = os.path.dirname(os.path.abspath(__file__))
ASSETS = os.path.join(HERE, "..", "assets")
SVG = os.path.join(ASSETS, "brand", "opendesk-icon.svg")
NS = "{http://www.w3.org/2000/svg}"


def parse_css(root):
    """`.cls-1{fill:...;stroke:...}` rules into {class: {prop: value}}."""
    rules = {}
    for style in root.iter(NS + "style"):
        for m in re.finditer(r"\.([\w-]+)\s*\{([^}]*)\}", style.text or ""):
            props = {}
            for decl in m.group(2).split(";"):
                if ":" in decl:
                    k, v = decl.split(":", 1)
                    props[k.strip()] = v.strip()
            rules[m.group(1)] = props
    return rules


def color(s):
    s = s.lstrip("#")
    if len(s) == 3:
        s = "".join(c * 2 for c in s)
    return tuple(int(s[i:i + 2], 16) for i in (0, 2, 4))


def bezier(p0, p1, p2, p3, n=24):
    out = []
    for i in range(1, n + 1):
        t = i / n
        mt = 1 - t
        out.append((
            mt ** 3 * p0[0] + 3 * mt * mt * t * p1[0] + 3 * mt * t * t * p2[0] + t ** 3 * p3[0],
            mt ** 3 * p0[1] + 3 * mt * mt * t * p1[1] + 3 * mt * t * t * p2[1] + t ** 3 * p3[1],
        ))
    return out


def path_points(d):
    """Flattens an absolute M/L/C/Z path into a list of subpaths (lists of points)."""
    toks = re.findall(r"[MLCZ]|-?\d*\.?\d+(?:e-?\d+)?", d)
    subs, cur, i, pos = [], [], 0, (0.0, 0.0)
    cmd = None
    while i < len(toks):
        if toks[i] in "MLCZ":
            cmd = toks[i]
            i += 1
            if cmd == "Z":
                if cur:
                    subs.append(cur)
                    cur = []
                continue
        if cmd == "M":
            if cur:
                subs.append(cur)
            pos = (float(toks[i]), float(toks[i + 1]))
            cur = [pos]
            i += 2
            cmd = "L"
        elif cmd == "L":
            pos = (float(toks[i]), float(toks[i + 1]))
            cur.append(pos)
            i += 2
        elif cmd == "C":
            c = [float(t) for t in toks[i:i + 6]]
            cur += bezier(pos, (c[0], c[1]), (c[2], c[3]), (c[4], c[5]))
            pos = (c[4], c[5])
            i += 6
        else:
            i += 1
    if len(cur) > 2:
        subs.append(cur)
    return [s for s in subs if len(s) > 2]


def render(size, ss):
    root = ET.parse(SVG).getroot()
    vb = [float(v) for v in root.get("viewBox").split()]
    css = parse_css(root)
    grad = {}
    for g in root.iter(NS + "linearGradient"):
        stops = [(float(s.get("offset")), color(s.get("stop-color"))) for s in g.iter(NS + "stop")]
        grad[g.get("id")] = (float(g.get("x1")), float(g.get("y1")), float(g.get("x2")), float(g.get("y2")), stops)

    big = size * ss
    k = big / vb[2]
    img = Image.new("RGBA", (big, big), (0, 0, 0, 0))

    def sc(pts):
        return [((x - vb[0]) * k, (y - vb[1]) * k) for x, y in pts]

    def style(el):
        return css.get((el.get("class") or "").split()[0], {}) if el.get("class") else {}

    def fill_poly(pts, fill, draw_target=img):
        if fill.startswith("url("):
            gid = fill[5:-1]
            x1, y1, x2, y2, stops = grad[gid]
            mask = Image.new("L", (big, big), 0)
            ImageDraw.Draw(mask).polygon(sc(pts), fill=255)
            gimg = Image.new("RGBA", (big, big))
            px = gimg.load()
            dx, dy = x2 - x1, y2 - y1
            den = dx * dx + dy * dy
            # Evaluate the gradient on a coarse grid and scale up: it is smooth.
            step = max(1, big // 128)
            small = Image.new("RGBA", (big // step + 1, big // step + 1))
            sp = small.load()
            for j in range(small.size[1]):
                for i in range(small.size[0]):
                    x = i * step / k + vb[0]
                    y = j * step / k + vb[1]
                    t = max(0.0, min(1.0, ((x - x1) * dx + (y - y1) * dy) / den))
                    c = stops[-1][1]
                    for (o0, c0), (o1, c1) in zip(stops, stops[1:]):
                        if o0 <= t <= o1:
                            u = (t - o0) / (o1 - o0) if o1 > o0 else 0
                            c = tuple(int(c0[n] + (c1[n] - c0[n]) * u) for n in range(3))
                            break
                    sp[i, j] = c + (255,)
            gimg = small.resize((big, big), Image.BILINEAR)
            img.paste(gimg, (0, 0), mask)
        else:
            ImageDraw.Draw(img).polygon(sc(pts), fill=color(fill) + (255,))

    def stroke_line(pts, width, col, closed=False):
        p = sc(pts + ([pts[0]] if closed else []))
        d = ImageDraw.Draw(img)
        w = max(1, round(width * k))
        d.line(p, fill=col + (255,), width=w, joint="curve")
        if len(p) > 1 and not closed:
            pass

    for el in root.iter():
        tag = el.tag.replace(NS, "")
        st = style(el)
        fill = st.get("fill", "none")
        stroke = st.get("stroke")
        sw = float(st.get("stroke-width", "1")) if stroke else 0
        if tag == "path":
            for sub in path_points(el.get("d", "")):
                if fill != "none":
                    fill_poly(sub, fill)
                if stroke and sw:
                    stroke_line(sub, sw, color(stroke), closed=True)
        elif tag == "rect":
            x, y, w, h = (float(el.get(a)) for a in ("x", "y", "width", "height"))
            if fill != "none":
                fill_poly([(x, y), (x + w, y), (x + w, y + h), (x, y + h)], fill)
        elif tag == "circle":
            cx, cy, r = (float(el.get(a)) for a in ("cx", "cy", "r"))
            d = ImageDraw.Draw(img)
            c = sc([(cx, cy)])[0]
            if stroke and sw:
                ro = (r + sw / 2) * k
                ri = (r - sw / 2) * k
                d.ellipse([c[0] - ro, c[1] - ro, c[0] + ro, c[1] + ro], fill=color(stroke) + (255,))
                d.ellipse([c[0] - ri, c[1] - ri, c[0] + ri, c[1] + ri], fill=color(fill) + (255,) if fill != "none" else None)
            elif fill != "none":
                ro = r * k
                d.ellipse([c[0] - ro, c[1] - ro, c[0] + ro, c[1] + ro], fill=color(fill) + (255,))
        elif tag in ("polygon", "polyline"):
            pts = [tuple(float(v) for v in p.split(",")) for p in el.get("points").split()]
            if tag == "polygon" and fill != "none" and len(pts) > 2:
                fill_poly(pts, fill)
            if stroke and sw:
                stroke_line(pts, sw, color(stroke), closed=(tag == "polygon"))
        elif tag == "line":
            pts = [(float(el.get("x1")), float(el.get("y1"))), (float(el.get("x2")), float(el.get("y2")))]
            if stroke and sw:
                stroke_line(pts, sw, color(stroke))

    return img.resize((size, size), Image.LANCZOS)


def png_bytes(im):
    b = io.BytesIO()
    im.save(b, "PNG")
    return b.getvalue()


def ico(entries):
    out = struct.pack("<HHH", 0, 1, len(entries))
    off = 6 + 16 * len(entries)
    body = b""
    for size, data in entries:
        out += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), off + len(body))
        body += data
    return out + body


def main():
    im256 = render(256, 4)
    im256.save(os.path.join(ASSETS, "icon-256.png"))
    sizes = {s: render(s, 8) for s in (16, 32, 48)}
    with open(os.path.join(ASSETS, "tray-32.rgba"), "wb") as f:
        f.write(sizes[32].tobytes())
    with open(os.path.join(ASSETS, "opendesk.ico"), "wb") as f:
        f.write(ico([(256, png_bytes(im256))] + [(s, png_bytes(sizes[s])) for s in (48, 32, 16)]))
    print("wrote icon-256.png, opendesk.ico, tray-32.rgba")


if __name__ == "__main__":
    main()
