"""Draws the weather icons and the plugin's own icon.

    python3 assets/draw.py        (needs rsvg-convert)

Every file holds the icons in the order of NAMES, which is also that of `Sky`
in src/forecast.rs:

- src/icons/color.rgba: 48 x 48, premultiplied RGBA, first the set for a dark
  dock, then the one for a light dock
- src/icons/pixel.rgba: the same at 16 x 16
- src/icons/outline.mask, solid.mask: 48 x 48, one byte of coverage a pixel.
  Wisp gives them its own icon color.
"""

import struct, subprocess, zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
NAMES = ["clear", "clear-night", "partly", "partly-night", "cloudy", "fog", "rain", "snow", "ice", "storm"]

SUN = '<g transform="translate({x} {y}) scale({s})"><circle r="9" fill="{sun}"/><g stroke="{sun}" stroke-width="3.4" stroke-linecap="round">' + "".join(
    f'<path transform="rotate({a})" d="M0-14V-18.500"/>' for a in range(0, 360, 45)) + "</g></g>"
MOON = '<path transform="translate({x} {y}) scale({s} {t})" d="M4-15A15.500 15.500 0 1 0 15 5A12.500 12.500 0 0 1 4-15Z" fill="{moon}"/>'
CLOUD = '<path transform="translate({x} {y}) scale({s})" d="M12 30a8.500 8.500 0 0 1-.8-16.960A12 12 0 0 1 34.400 11.200A9.500 9.500 0 0 1 36 30Z" fill="{cloud}"/>'
DROP = '<path d="M{x} {y}l-2.600 7" stroke="{rain}" stroke-width="3.400" stroke-linecap="round"/>'
FLAKE = '<g transform="translate({x} {y})" stroke="{snow}" stroke-width="2.200" stroke-linecap="round"><path d="M0-4V4M-3.500-2L3.500 2M-3.500 2L3.500-2"/></g>'

TONES = [
    dict(sun="#ffc83d", moon="#ffe08a", cloud="#ccd6e8", rain="#5db4ff", snow="#e8f4ff", bolt="#ffc83d", fog="#ccd6e8"),
    dict(sun="#f29a00", moon="#7a6fd0", cloud="#7f8ea8", rain="#1477d4", snow="#3d8fd1", bolt="#e08a00", fog="#7f8ea8"),
]


def svg(name, tone):
    sun = lambda x, y, s: SUN.format(x=x, y=y, s=s, **tone)
    moon = lambda x, y, s: MOON.format(x=x, y=y, s=s, t=abs(s), **tone)
    cloud = lambda x=0, y=0, s=1: CLOUD.format(x=x, y=y, s=s, **tone)
    # A gap around the cloud keeps it apart from the sun without an outline.
    behind = lambda back: ('<mask id="m"><rect width="48" height="48" fill="#fff"/><path transform="translate(1 11)" '
        'd="M12 30a8.500 8.500 0 0 1-.8-16.960A12 12 0 0 1 34.400 11.200A9.500 9.500 0 0 1 36 30Z" fill="#000" stroke="#000" '
        f'stroke-width="5"/></mask><g mask="url(#m)">{back}</g>' + cloud(1, 11))
    drops = lambda *at: "".join(DROP.format(x=x, y=y, **tone) for x, y in at)
    flakes = lambda *at: "".join(FLAKE.format(x=x, y=y, **tone) for x, y in at)
    return {
        "clear": sun(24, 24, 1.15),
        "clear-night": moon(23, 25, 1.2),
        "partly": behind(sun(31, 17, .85)),
        "partly-night": behind(moon(30, 16, -.85)),
        "cloudy": cloud(0, 7),
        "fog": cloud(0, -1) + f'<g stroke="{tone["fog"]}" stroke-width="3.400" stroke-linecap="round" opacity=".8"><path d="M9 35.500H33M15 42.500H39"/></g>',
        "rain": cloud(0, 0) + drops((16, 35), (25, 35), (34, 35)),
        "snow": cloud(0, 0) + flakes((14, 39), (24.500, 39), (35, 39)),
        "ice": cloud(0, 0) + drops((16, 35), (35.500, 35)) + flakes((25, 39)),
        "storm": cloud(0, 0) + f'<path d="M27 27l-9 10h5.500l-3 8.500 10-11.500h-5.500l4.500-7z" fill="{tone["bolt"]}"/>',
    }[name]


CLOUD_PATH = "M12 30a8.500 8.500 0 0 1-.8-16.960A12 12 0 0 1 34.400 11.200A9.500 9.500 0 0 1 36 30Z"


def solid(name):
    white = dict.fromkeys(TONES[0], "#fff")
    if name != "storm":
        return svg(name, white)
    bolt = "M27 25l-10 12.500h6l-3 9 11-13h-6l5-8.500z"
    return ('<mask id="b"><rect width="48" height="48" fill="#fff"/>'
            f'<path d="{bolt}" fill="#000" stroke="#000" stroke-width="5"/></mask>'
            f'<path mask="url(#b)" d="{CLOUD_PATH}" fill="#fff"/><path d="{bolt}" fill="#fff"/>')


def outline(name):
    pen = 'fill="none" stroke="#fff" stroke-width="2.800" stroke-linecap="round" stroke-linejoin="round"'
    cloud = lambda x=0, y=0: f'<path {pen} transform="translate({x} {y})" d="{CLOUD_PATH}"/>'
    rays = lambda angles: "".join(f'<path transform="rotate({a})" d="M0-14.500V-18"/>' for a in angles)
    sun = lambda x, y, s: f'<g {pen} transform="translate({x} {y}) scale({s})"><circle r="8.500"/>{rays(range(0, 360, 45))}</g>'
    moon = lambda x, y, s: f'<path {pen} transform="translate({x} {y}) scale({s} {abs(s)})" d="M4-14A14.500 14.500 0 1 0 14 5A11.500 11.500 0 0 1 4-14Z"/>'
    behind = lambda back: ('<mask id="o"><rect width="48" height="48" fill="#fff"/>'
                           f'<path transform="translate(1 12)" d="{CLOUD_PATH}" fill="#000" stroke="#000" stroke-width="7"/></mask>'
                           f'<g mask="url(#o)">{back}</g>' + cloud(1, 12))
    line = lambda d: f'<path {pen} d="{d}"/>'
    flake = lambda x: line(f"M{x} 35.500v7M{x - 3} 37.250l6 3.500M{x - 3} 40.750l6-3.500").replace("2.800", "1.900")
    drop = lambda x: line(f"M{x} 36l-2.200 6.500")
    return {
        "clear": sun(24, 24, 1.15), "clear-night": moon(23, 25, 1.2),
        "partly": behind(sun(31, 17, .9)), "partly-night": behind(moon(30, 16, -.85)),
        "cloudy": cloud(0, 7), "fog": cloud(0, 0) + line("M9 36.500H33M15 43H39"),
        "rain": cloud() + drop(16) + drop(25) + drop(34), "snow": cloud() + flake(14) + flake(24.5) + flake(35),
        "ice": cloud() + drop(16) + flake(25) + drop(35.5),
        "storm": f'<mask id="q"><rect width="48" height="48" fill="#fff"/><path d="M27 24l-9 12h6.500l-3.500 9" fill="none" stroke="#000" stroke-width="8"/></mask><g mask="url(#q)">{cloud()}</g>' + line("M27 24l-9 12h7l-3.500 9"),
    }[name]


# Pixel art: S sun, M moon, C cloud, c its shaded edge, R rain, W snow, B bolt, F fog.
PIXELS = {
    "sun": ["................", ".......SS.......", "..S....SS....S..", "...S........S...", "......SSSS......", ".....SSSSSS.....",
            "....SSSSSSSS....", ".SS.SSSSSSSS.SS.", ".SS.SSSSSSSS.SS.", "....SSSSSSSS....", ".....SSSSSS.....", "......SSSS......",
            "...S........S...", "..S....SS....S..", ".......SS.......", "................"],
    "moon": ["................", "................", ".....MMM........", "....MMM.........", "...MMM..........", "...MMM..........",
             "..MMMM..........", "..MMMM..........", "..MMMMM.........", "..MMMMMM....M...", "...MMMMMMMMMM...", "...MMMMMMMMMM...",
             "....MMMMMMMM....", "......MMMM......", "................", "................"],
    "cloud": ["......CCCC......", ".....CCCCCC.....", "....CCCCCCCCC...", "..CCCCCCCCCCCC..", ".CCCCCCCCCCCCCC.",
              ".CCCCCCCCCCCCCC.", ".cCCCCCCCCCCCCc.", "..cccccccccccc.."],
    "small sun": ["..........S.....", ".......S.....S..", ".........SSS....", "........SSSSS...", "......S.SSSSS.S.", "........SSSSS...", ".........SSS....", ".............S.."],
    "small moon": ["................", "..........MM....", "............MM..", "............MMM.", "............MMM.", "...........MMMM.", "........MMMMMM..", ".........MMMM..."],
}


def pixel(name, tone):
    grid = [["."] * 16 for _ in range(16)]

    def put(rows, top, gap=False):
        if gap:
            for y, row in enumerate(rows):
                for x, dot in enumerate(row):
                    if dot != ".":
                        for nx, ny in ((x - 1, y), (x + 1, y), (x, y - 1)):
                            if 0 <= nx < 16 and 0 <= ny + top < 16:
                                grid[ny + top][nx] = "."
        for y, row in enumerate(rows):
            for x, dot in enumerate(row):
                if dot != "." and y + top < 16:
                    grid[y + top][x] = dot

    if name in ("clear", "clear-night"):
        put(PIXELS["sun" if name == "clear" else "moon"], 0)
    elif name in ("partly", "partly-night"):
        put(PIXELS["small sun" if name == "partly" else "small moon"], 0)
        put(PIXELS["cloud"], 7, gap=True)
    else:
        put(PIXELS["cloud"], 4 if name == "cloudy" else 1)
        below = {
            "fog": ["..FFFFFFFFF.....", "................", "....FFFFFFFFFF.."],
            "rain": ["....R...R...R...", "...R...R...R....", "................", "..R...R...R....."],
            "snow": ["...W....W....W..", "..W.W..W.W..W.W.", "...W....W....W.."],
            "ice": ["....R...W...R...", "...R...W.W.R....", "........W......."],
            "storm": [".......BBB......", "......BBB.......", ".....BBBBB......", ".......BB.......", "......BB........", "......B........."],
        }.get(name)
        if below:
            put(below, 8 if name == "storm" else 10)
    shade = {"#ccd6e8": "#9fb0cc", "#7f8ea8": "#5f6e88"}[tone["cloud"]]
    colors = dict(S=tone["sun"], M=tone["moon"], C=tone["cloud"], c=shade, R=tone["rain"], W=tone["snow"], B=tone["bolt"], F=tone["fog"])
    out = bytearray()
    for row in grid:
        for dot in row:
            out += bytes.fromhex(colors[dot][1:]) + b"\xff" if dot != "." else bytes(4)
    return bytes(out)


def render(body, side, box=48):
    doc = f'<svg xmlns="http://www.w3.org/2000/svg" width="{side}" height="{side}" viewBox="0 0 {box} {box}">{body}</svg>'
    return subprocess.run(["rsvg-convert"], input=doc.encode(), stdout=subprocess.PIPE, check=True).stdout


def pixels(png):
    """The RGBA rows of a plain 8-bit PNG."""
    at, data = 8, b""
    while at < len(png):
        size, kind = struct.unpack(">I4s", png[at:at + 8])
        body = png[at + 8:at + 8 + size]
        if kind == b"IHDR":
            width, height, depth, color = struct.unpack(">IIBB", body[:10])
            assert (depth, color) == (8, 6)
        data += body if kind == b"IDAT" else b""
        at += 12 + size
    raw, out, before = zlib.decompress(data), bytearray(), bytearray(width * 4)
    for y in range(height):
        kind, row = raw[y * (width * 4 + 1)], bytearray(raw[y * (width * 4 + 1) + 1:(y + 1) * (width * 4 + 1)])
        for i in range(len(row)):
            left, up, corner = (row[i - 4] if i > 3 else 0), before[i], (before[i - 4] if i > 3 else 0)
            guess = left + up - corner
            paeth = min((abs(guess - left), 0, left), (abs(guess - up), 1, up), (abs(guess - corner), 2, corner))[2]
            row[i] = (row[i] + [0, left, up, (left + up) // 2, paeth][kind]) & 255
        out += row
        before = row
    return bytes(out)


if __name__ == "__main__":
    folder = HERE.parent / "src/icons"
    folder.mkdir(exist_ok=True)
    out = bytearray()
    for tone in TONES:
        for name in NAMES:
            rgba = pixels(render(svg(name, tone), 48))
            for i in range(0, len(rgba), 4):
                r, g, b, a = rgba[i:i + 4]
                out += bytes((r * a // 255, g * a // 255, b * a // 255, a))
    (folder / "color.rgba").write_bytes(out)
    (folder / "pixel.rgba").write_bytes(b"".join(pixel(name, tone) for tone in TONES for name in NAMES))
    for kind in (outline, solid):
        masks = b"".join(pixels(render(kind(name), 48))[3::4] for name in NAMES)
        (folder / f"{kind.__name__}.mask").write_bytes(masks)
    icon = ('<defs><linearGradient id="t" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#2f7fd6"/>'
            '<stop offset="1" stop-color="#123a78"/></linearGradient></defs><rect width="96" height="96" rx="21" fill="url(#t)"/>'
            '<g transform="translate(14 13) scale(1.420)">' + svg("partly", {**TONES[0], "cloud": "#f3f7ff"}) + "</g>")
    (HERE.parent / "icon.svg").write_text(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 96 96">{icon}</svg>\n')
    (HERE.parent / "icon.png").write_bytes(render(icon, 96, 96))
