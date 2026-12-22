"""Draw synthetic source frames and measure layouts and captions in decoded RGB."""

from collections import Counter

WIDTH, HEIGHT = 360, 640


def face_pixel(x, y, faces, checker):
    if checker:
        color = (20, 60, 30) if (x // 40 + y // 40) % 2 else (150, 170, 90)
    else:
        ramp = (y - 145) // 14
        color = (96 + ramp, 110 + ramp, 120 + ramp)
    for center_x, radius in faces:
        horizontal = (x - center_x) / radius
        vertical = (y - 145) / radius
        if abs(horizontal) < 1.5 and 1.05 + 0.25 * horizontal**2 < vertical < 3:
            color = (40, 50, 90)
        if abs(horizontal) < 0.38 and 0.8 < vertical < 1.4:
            color = (190, 140, 115)
        head = (horizontal / 0.78)**2 + (vertical / 1.05)**2
        hair = (horizontal / 0.9)**2 + ((vertical + 0.15) / 1.12)**2
        if hair < 1 and vertical < 0.1:
            color = (45, 30, 22)
        if head < 1 and vertical > -0.62 + 0.25 * horizontal**2:
            shade = 1 - 0.35 * max(0, horizontal * 0.7 + vertical * 0.3) - 0.15 * head
            color = tuple(int(channel * shade) for channel in (224, 172, 142))
            for eye_center in (-0.32, 0.32):
                eye_x = horizontal - eye_center
                eye_y = vertical + 0.12
                if (eye_x / 0.17)**2 + (eye_y / 0.085)**2 < 1:
                    color = (240, 238, 235)
                if (eye_x / 0.075)**2 + (eye_y / 0.08)**2 < 1:
                    color = (35, 25, 20)
                if abs(eye_x) < 0.2 and abs(vertical + 0.32 - 0.25 * eye_x**2) < 0.035:
                    color = (50, 34, 26)
            if 0 < horizontal < 0.11 * (vertical + 0.15) / 0.5 + 0.02 and -0.05 < vertical < 0.32:
                color = tuple(int(channel * 0.86) for channel in color)
            if (horizontal / 0.13)**2 + ((vertical - 0.33) / 0.05)**2 < 1:
                color = (165, 110, 92)
            if (horizontal / 0.27)**2 + ((vertical - 0.58) / 0.075)**2 < 1:
                color = (176, 72, 72)
            if abs(horizontal) < 0.25 and abs(vertical - 0.58) < 0.012:
                color = (95, 35, 38)
    return color


def portrait_source(directory, name, faces, *, checker=False):
    image = directory / f"{name}.ppm"
    rgb = bytearray()
    for y in range(360):
        for x in range(640):
            rgb.extend(face_pixel(x, y, faces, checker))
    image.write_bytes(b"P6\n640 360\n255\n" + rgb)
    return image


def row_colors(frame, y):
    row = frame[y * WIDTH * 3:(y + 1) * WIDTH * 3]
    return zip(row[::3], row[1::3], row[2::3])


def bands(values, gap=1):
    groups = []
    for value in sorted(set(values)):
        if not groups or value - groups[-1][-1] > gap:
            groups.append([])
        groups[-1].append(value)
    return groups


def face_count(frame, top, bottom):
    skin = Counter()
    for y in range(top, bottom, 2):
        for x, (r, g, b) in enumerate(row_colors(frame, y)):
            if r > 140 and r - g > 28 and g - b > 12:
                skin[x] += 1
    return sum(
        len(group) > 16
        for group in bands((x for x, count in skin.items() if count > 12), gap=8)
    )


def picture_layout(frame):
    active = [y for y in range(HEIGHT) if any(max(rgb) > 25 for rgb in row_colors(frame, y))]
    top, bottom = min(active), max(active) + 1
    if top >= 38:
        assert bottom < HEIGHT * 0.85, (top, bottom)
        if abs(top - 80) <= 2:
            assert abs(bottom - 282) <= 2 and face_count(frame, top, bottom) == 0, (top, bottom)
            return "resize", bottom, None
        assert abs(top - 40) <= 2 and face_count(frame, top, bottom) == 1, (top, bottom)
        return "single", bottom, None

    assert (top, bottom) == (0, HEIGHT), (top, bottom)
    # Each pane starts a different view of the source. Compare rows across
    # the join, then require the pane contents to agree with that boundary.
    def edge(y):
        before = row_colors(frame, y - 2)
        after = row_colors(frame, y + 1)
        return sum(abs(g1 - g2) for (_, g1, _), (_, g2, _) in zip(before, after)) / WIDTH

    expected = {240: (2, 1), 320: (1, 1), 400: (1, 2)}
    candidates = []
    for nominal, counts in expected.items():
        seam = max(range(nominal - 2, nominal + 3), key=edge)
        if (face_count(frame, 0, seam), face_count(frame, seam, HEIGHT)) == counts:
            candidates.append((edge(seam), seam, nominal))
    assert candidates, "no split with the expected pane contents"
    strength, seam, nominal = max(candidates)
    assert strength > 10, ("no pane boundary", strength, seam)
    name = {240: "split-6-10", 320: "split-8-8", 400: "split-10-6"}[nominal]
    return name, bottom, seam


def foreground(frame, clean):
    return {
        (pixel % WIDTH, pixel // WIDTH)
        for pixel, (r, g, b) in enumerate(zip(frame[::3], frame[1::3], frame[2::3]))
        if min(r, g, b) > 210 and min(clean[pixel * 3:pixel * 3 + 3]) < 175
    }


def assert_caption(mask, reference, layout, lines):
    name, bottom, seam = layout
    assert mask and reference, ("missing caption", name)
    xs, ys = zip(*mask)
    assert 0 < min(xs) <= max(xs) < WIDTH - 1, (name, min(xs), max(xs))
    assert 0 < min(ys) <= max(ys) < HEIGHT - 1, (name, min(ys), max(ys))
    assert abs((min(xs) + max(xs)) / 2 - WIDTH / 2) < 8, name
    bands_found = bands(ys, gap=2)
    assert len(bands_found) == lines, (name, len(bands_found), lines)
    if seam is None:
        assert min(ys) >= bottom, (name, bottom, min(ys))
        offsets = [0]
    else:
        assert abs((min(ys) + max(ys)) / 2 - seam) <= HEIGHT * 0.02, (
            name, seam, min(ys), max(ys)
        )
    reference_bands = bands((y for _, y in reference), gap=2)
    assert len(reference_bands) == lines, (name, reference_bands)
    for rows, reference_rows in zip(bands_found, reference_bands):
        glyphs = {(x, y) for x, y in mask if rows[0] <= y <= rows[-1]}
        expected = {(x, y) for x, y in reference if reference_rows[0] <= y <= reference_rows[-1]}
        if seam is not None:
            # libass pads separate cues further apart than lines of one event.
            shift = rows[0] - reference_rows[0]
            offsets = range(shift - 2, shift + 3)
        shift_x = (-1, 0, 1) if seam is not None else (0,)
        overlap = max(
            sum((x - dx, y - dy) in expected for x, y in glyphs)
            for dx in shift_x for dy in offsets
        )
        tolerance = 0.63 if seam is not None else 0.80
        assert overlap / max(len(glyphs), len(expected)) > tolerance, (
            name, overlap, len(glyphs), len(expected)
        )


def styled_ink(frame):
    pixels = {}
    for index, (r, g, b) in enumerate(zip(frame[::3], frame[1::3], frame[2::3])):
        if min(g, b) > 150 and min(g, b) - r > 85:
            pixels[(index % WIDTH, index // WIDTH)] = "cyan"
        elif r > 165 and r - max(g, b) > 115:
            pixels[(index % WIDTH, index // WIDTH)] = "red"
    return pixels
