"""What a camera sees that is held at the pairing screen, for the phone lab.

read-screen.py <picture of the screen> <where the seen part goes>

The square on the right of the card, where the QR code stands, is cut out of the picture. Prints the words of the code; nothing when it is
not there (yet). Needs Pillow and zxing-cpp.
"""

import sys

import zxingcpp
from PIL import Image

picture, seen = sys.argv[1:]
screen = Image.open(picture).convert("RGB")
# The card is in the middle of the screen, and the square has its place in the card whatever the size of the screen.
left, top = screen.width // 2 + 20, screen.height // 2 - 163
square = screen.crop((left, top, left + 400, top + 300))
square.save(seen)
print(*(code.text for code in zxingcpp.read_barcodes(square)))
