"""Math functions and colors made of colors (ADR 0208): sums and products of 100,000 steps whose
text is read, products of a million factors, relative colors nested as deep as the parser lets
them be, long ones on many elements and 200,000 different ones. Each page has a script that logs
`... ok` after it read a computed value, which forces the style and layout."""

from swbtools.hostile_cases.core import Page, case, doc

JS = ("--js", "--settle-ms", "500")


@case(
    "`calc()` with 100,000 terms after a step with units, 100,000 factors with units, 100,000 "
    "functions, and a product of 1,000,000 numbers, set and read as text by a script that logs "
    "`math text ok`: the text takes linear time, and a product that is too deep for the stack is "
    "invalid (ADR 0208)",
    time_limit_s=30,
    expect_log="math text ok",
    swb_args=JS,
)
def math_text_of_100000_steps() -> Page:
    script = """
const el = document.getElementById('a');
for (const [first, step, count] of [
  ['10px * 2px / 1px', ' + 1px', 100000],
  ['1em * 1px / 1px', ' + 1%', 100000],
  ['1em / 1px * 1px', ' * (1em / 1px)', 200],
  ['abs(1em)', ' + abs(1em)', 100000],
  ['1px', ' * 1', 1000000],
  ['1px', ' + 1px * sign(1em)', 100000],
]) {
  el.style.width = `calc(${first}${step.repeat(count)})`;
  el.style.width.length;
  getComputedStyle(el).width;
}
console.warn('math text ok');
"""
    return Page(doc(f"<div id=a>a</div><script>{script}</script>"))


@case(
    "Relative colors, `contrast-color()`, `light-dark()` and `color-mix()` of `currentcolor` "
    "nested 20, 60 and 20,000 levels deep on 20,000 boxes: a level does not parse the levels "
    "below it more than once, and too deep ones are invalid; logs `deep colors ok` (ADR 0208)",
    time_limit_s=30,
    expect_log="deep colors ok",
    swb_args=JS,
)
def colors_of_colors_nested() -> Page:
    rules = []
    for i, (start, end) in enumerate(
        [
            ("rgb(from ", " r g b)"),
            ("contrast-color(", ")"),
            ("color-mix(in srgb, red, ", ")"),
            ("color-mix(in srgb, red, rgb(from light-dark(red, ", ") r g b))"),
        ]
    ):
        for depth in (20, 60, 20000):
            color = f"{start * depth}currentcolor{end * depth}"
            rules.append(f".c{i}{{background-color:{color}}}")
    boxes = "".join(f"<div class=c{i % 4}></div>" for i in range(20000))
    script = "getComputedStyle(document.querySelector('.c0')).backgroundColor;"
    return Page(
        doc(
            f"{boxes}<script>{script}console.warn('deep colors ok')</script>",
            f"div{{height:1px}}{''.join(rules)}",
        )
    )


@case(
    "A relative color of `currentcolor` with a channel of 400 and of 100,000 terms on 50,000 "
    "boxes, and 200,000 different colors that wait for `currentcolor`: such a color is evaluated "
    "for each element, so a long one is invalid, and the table of colors has a limit; logs "
    "`long colors ok` (ADR 0208)",
    time_limit_s=40,
    expect_log="long colors ok",
    swb_args=JS,
)
def colors_of_colors_long_and_many() -> Page:
    def color(terms: int) -> str:
        return f"rgb(from currentcolor calc({' + '.join(['r * 0.001'] * terms)}) g b)"

    many = "".join(
        f".m{i}{{color:rgb(from currentcolor r g calc(b + {i / 7}))}}" for i in range(200000)
    )
    boxes = "<div></div>" * 50000 + "".join(f"<p class=m{i}>x" for i in range(0, 200000, 100))
    script = "getComputedStyle(document.querySelector('div')).backgroundColor;"
    return Page(
        doc(
            f"{boxes}<script>{script}console.warn('long colors ok')</script>",
            f"div{{height:1px;background:{color(400)};background:{color(100000)}}}{many}",
        )
    )
