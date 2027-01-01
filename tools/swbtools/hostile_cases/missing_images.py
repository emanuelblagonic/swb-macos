"""Images that do not load, with their icons, texts and frames (ADR 0224)."""

from swbtools.hostile_cases.core import Page, case, doc

_BAD = "src='x-none:1'"


@case(
    "missing images: 20,000 with a text, a frame or an icon only, one text of 1 MB, and 100 of "
    "10 KB (ADR 0224)"
)
def missing_images_many() -> Page:
    kinds = (
        f"<img {_BAD} alt='a picture'><img {_BAD} width=50 height=40 title=t>"
        f"<img {_BAD}><input type=image {_BAD}>"
    )
    long = f"<img {_BAD} alt='{'word ' * 200_000}'>"
    texts = f"<img {_BAD} alt='{'word ' * 2000}'>" * 100
    return Page(doc(kinds * 5000 + long + texts))


@case(
    "missing images: every pair of extreme widths and heights, in HTML and in inline SVG (ADR 0224)"
)
def missing_images_extreme_sizes() -> Page:
    sizes = ("1e9", "0", "-5", "99999999999", "nan", "1%", "1e30%", "1e-30")
    pairs = [(w, h) for w in sizes for h in sizes]
    images = "".join(
        f"<img {_BAD} width={w} height={h} title=t><input type=image {_BAD} width={w} height={h}>"
        for w, h in pairs
    )
    shapes = "".join(f"<image href='x-none:1' width='{w}' height='{h}'/>" for w, h in pairs)
    return Page(doc(f"{images}<svg width=800 height=600>{shapes * 50}</svg>"))


@case(
    "missing images: a script changes the text of 1,000 among 2,000 images, 20,000 images "
    "outside the document and the type of a button 300 times, and asks for a size each "
    "time (ADR 0224)"
)
def missing_images_changes() -> Page:
    images = f"<div><img {_BAD} alt='a picture'></div>" * 2000
    script = (
        "const a=document.images,b=document.getElementById('b');let n=0;"
        "function f(){for(let i=0;i<200;i++){a[i].alt='n'+n;a[i].offsetWidth}"
        "if(++n<5)setTimeout(f);else g()}"
        "function g(){for(let i=0;i<20000;i++){new Image().alt='x'+i;b.offsetWidth}"
        "for(let i=0;i<300;i++){b.type=i%2?'image':'text';b.offsetWidth}"
        "document.title='done '+n}"
        "setTimeout(f)"
    )
    return Page(doc(f"<input id=b {_BAD} alt=go>{images}<script>{script}</script>"))
