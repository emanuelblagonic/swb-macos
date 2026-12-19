"""Outlines that follow `border-radius` (M22 step 7.1). The outline radii are the border radii
plus the offset and the width; these cases check huge values, negative offsets far past the box
and many rounded dashed and dotted outlines."""

from swbtools.hostile_cases.core import Page, case, doc


@case(
    "A box with `border-radius: 1000000px`, an outline of 1,000,000 px (offset 1,000,000 px) in "
    "each style: the radii and the widths are huge, and the paint finishes (M22 step 7.1)",
    time_limit_s=30,
    rss_limit_mib=2048,
)
def outline_radius_huge_values() -> Page:
    styles = ["solid", "dashed", "dotted", "double", "groove", "ridge", "inset", "outset"]
    boxes = "".join(
        f"<div style='width:50px;height:50px;margin:10px;border-radius:1000000px;"
        f"outline:1000000px {st} #b16286;outline-offset:1000000px'></div>"
        for st in styles
    )
    return Page(doc(boxes))


@case(
    "Boxes with rounded corners and an outline offset of -1,000,000 px (far past the box), "
    "elliptical and percentage radii, widths of 10,000 px (M22 step 7.1)",
    time_limit_s=30,
    rss_limit_mib=2048,
)
def outline_radius_negative_offsets() -> Page:
    boxes = "".join(
        f"<div style='width:80px;height:60px;margin:10px;border-radius:{r};"
        f"outline:{w}px dashed #222;outline-offset:{o}px'></div>"
        for r, w, o in [
            ("50%", 10000, -1000000),
            ("40px/10px", 4, -30),
            ("10% 90% / 80% 5%", 30, -35),
            ("1000px", 10000, -10000),
            ("25px", 4, -200),
            ("0 30px", 6, -25),
        ]
    )
    return Page(doc(boxes))


@case(
    "10,000 boxes with rounded dashed and dotted outlines (alternating, radii and offsets that "
    "differ per box) (M22 step 7.1)",
    time_limit_s=30,
    rss_limit_mib=2048,
)
def outline_radius_10000_dashed_dotted() -> Page:
    boxes = "".join(
        f"<div style='display:inline-block;width:30px;height:20px;margin:6px;"
        f"border-radius:{3 + i % 12}px;outline:{2 + i % 4}px {'dashed' if i % 2 else 'dotted'} "
        f"#444;outline-offset:{i % 5}px'></div>"
        for i in range(10000)
    )
    return Page(doc(boxes))
