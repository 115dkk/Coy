"""What a camera or a person sees who looks at the pairing screen, for the phone lab.

read-screen.py code|digits <picture of the screen> <where the seen part goes>

The square on the right of the card is cut out of the picture: the QR code stands in it first, then the six digits. Prints the words of
the code or the digits; nothing when they are not there (yet). Needs Pillow, zxing-cpp and tesserocr; TESSDATA_PREFIX names the folder of
eng.traineddata.
"""

import sys

from PIL import Image

what, picture, seen = sys.argv[1:]
screen = Image.open(picture).convert("RGB")
# The card is in the middle of the screen, and the square has its place in the card whatever the size of the screen.
left, top = screen.width // 2 + 20, screen.height // 2 - 163
square = screen.crop((left, top, left + 400, top + 300))
square.save(seen)

if what == "code":
    import zxingcpp

    print(*(code.text for code in zxingcpp.read_barcodes(square)))
else:
    from tesserocr import PSM, PyTessBaseAPI

    # Only the square: in a whole screen, mostly empty, the reader finds no text at all.
    with PyTessBaseAPI(lang="eng", psm=PSM.SINGLE_BLOCK) as reader:
        reader.SetImage(square.convert("L"))
        lines = ("".join(line.split()) for line in reader.GetUTF8Text().splitlines())
        print(next((line for line in lines if len(line) == 6 and line.isdecimal()), ""))
