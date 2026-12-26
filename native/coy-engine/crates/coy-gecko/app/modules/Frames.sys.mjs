import { ctypes } from 'resource://gre/modules/ctypes.sys.mjs';

const { voidptr_t: ptr, size_t: size, int, uint32_t: dword } = ctypes;

// MAP_FAILED and INVALID_HANDLE_VALUE are both (void *) -1.
function invalid(address) {
  return ctypes.cast(address, ctypes.intptr_t).value.toString() === '-1';
}

function linuxFile(path, libc) {
  const abi = ctypes.default_abi;
  const open = libc.declare('open', abi, int, ctypes.char.ptr, int);
  const close = libc.declare('close', abi, int, int);
  const seek = libc.declare('lseek64', abi, ctypes.int64_t, int, ctypes.int64_t, int);
  const map = libc.declare('mmap64', abi, ptr, ptr, size, int, int, int, ctypes.int64_t);
  const unmap = libc.declare('munmap', abi, int, ptr, size);
  const fd = open(path, 2 | 0x80000); // O_RDWR | O_CLOEXEC
  if (fd < 0) throw new Error('Cannot open the frame file');
  try {
    const bytes = checkedSize(seek(fd, 0, 2)); // SEEK_END
    const address = map(null, bytes, 3, 1, fd, 0); // PROT_READ | PROT_WRITE, MAP_SHARED
    if (invalid(address) || address.isNull()) throw new Error('Cannot map the frame file');
    return { address, bytes, close: () => unmap(address, bytes) };
  } finally {
    close(fd);
  }
}

function windowsFile(path, kernel) {
  const abi = ctypes.winapi_abi;
  const open = kernel.declare('CreateFileW', abi, ptr, ctypes.char16_t.ptr, dword, dword, ptr, dword, dword, ptr);
  const close = kernel.declare('CloseHandle', abi, int, ptr);
  const getSize = kernel.declare('GetFileSizeEx', abi, int, ptr, ctypes.int64_t.ptr);
  const create = kernel.declare('CreateFileMappingW', abi, ptr, ptr, ptr, dword, dword, dword, ptr);
  const map = kernel.declare('MapViewOfFile', abi, ptr, ptr, dword, dword, dword, size);
  const unmap = kernel.declare('UnmapViewOfFile', abi, int, ptr);
  // Read and write, share read/write/delete, OPEN_EXISTING.
  const file = open(path, 0xc0000000, 7, null, 3, 0, null);
  if (invalid(file)) throw new Error('Cannot open the frame file');
  try {
    const length = ctypes.int64_t();
    if (!getSize(file, length.address())) throw new Error('Cannot measure the frame file');
    const bytes = checkedSize(length.value);
    const mapping = create(file, null, 4, 0, 0, null); // PAGE_READWRITE, entire file
    if (mapping.isNull()) throw new Error('Cannot create the frame mapping');
    try {
      const address = map(mapping, 2, 0, 0, bytes); // FILE_MAP_WRITE
      if (address.isNull()) throw new Error('Cannot map the frame file');
      return { address, bytes, close: () => unmap(address) };
    } finally {
      close(mapping);
    }
  } finally {
    close(file);
  }
}

function checkedSize(length) {
  const bytes = Number(length.toString());
  if (!Number.isSafeInteger(bytes) || bytes <= 0 || bytes % 4) throw new Error('Invalid frame file size');
  return bytes;
}

class Picture {
  constructor(path) {
    const windows = Services.appinfo.OS === 'WINNT';
    this.libc = ctypes.open(windows ? 'msvcrt.dll' : 'libc.so.6');
    try {
      this.copy = this.libc.declare('memcpy', ctypes.default_abi, ptr, ptr, ptr, size);
      this.fill = this.libc.declare('memset', ctypes.default_abi, ptr, ptr, int, size);
      if (windows) this.kernel = ctypes.open('kernel32.dll');
      this.file = windows ? windowsFile(path, this.kernel) : linuxFile(path, this.libc);
      this.pixels = ctypes.cast(this.file.address, dword.array(this.file.bytes / 4).ptr).contents;
    } catch (error) {
      this.close();
      throw error;
    }
  }

  close() {
    this.file?.close();
    this.kernel?.close();
    this.libc.close();
  }

  white(width, height) {
    this.fill(this.file.address, 255, width * height * 4);
  }

  write(words, stride, { x, y, w, h }) {
    // Swap red and blue in the canvas readback, not through one native call per pixel.
    for (let i = 0; i < words.length; ++i) {
      const rgba = words[i];
      words[i] = (rgba & 0xff00ff00) | ((rgba & 255) << 16) | ((rgba >>> 16) & 255);
    }
    const start = y * stride + x;
    if (w === stride) {
      this.copy(this.pixels.addressOfElement(start), words, words.byteLength);
    } else {
      for (let row = 0; row < h; ++row) {
        this.copy(this.pixels.addressOfElement(start + row * stride), words.subarray(row * w, (row + 1) * w), w * 4);
      }
    }
  }
}

// ESR's WebRender often invalidates the root frame, even for a blinking caret.
// Narrow that upper bound against our last readback before touching shared memory.
function changes(before, words, stride, { x, y, w, h }) {
  let left = w, right = -1, top = h, bottom = -1;
  for (let row = 0; row < h; row++) {
    const from = row * w;
    const base = (y + row) * stride + x;
    let first = 0;
    while (first < w && before[base + first] === words[from + first]) first++;
    if (first === w) continue;
    let last = w - 1;
    while (last > first && before[base + last] === words[from + last]) last--;
    before.set(words.subarray(from + first, from + last + 1), base + first);
    left = Math.min(first, left);
    right = Math.max(last, right);
    top = Math.min(top, row);
    bottom = row;
  }
  if (bottom < 0) return null;
  const width = right - left + 1;
  if (width < w || top) {
    for (let row = top; row <= bottom; row++) words.copyWithin((row - top) * width, row * w + left, row * w + right + 1);
  }
  return { x: x + left, y: y + top, w: width, h: bottom - top + 1 };
}

export class Frames {
  constructor(page) {
    this.page = page;
    this.showing = page.visible;
    this.number = 0;
    this.waiting = false;
    this.white = false;
    this.afterPaint = event => this.painted(event.boundingClientRect);
    page.win.addEventListener('MozAfterPaint', this.afterPaint);
  }

  resize({ frames, width, height }) {
    if (this.closed) return;
    this.path ??= frames;
    this.width = width;
    this.height = height;
    if (this.page.dead && !this.picture) return;
    try {
      this.picture ??= new Picture(this.path);
      const capacity = this.picture.file.bytes / 4;
      if (!Number.isSafeInteger(width) || !Number.isSafeInteger(height) || width <= 0 || height <= 0 || width * height > capacity) {
        throw new Error('Invalid frame dimensions');
      }
      this.context = null;
      this.previous = null;
      this.whole();
    } catch (error) {
      this.fail(error);
    }
  }

  visible(on) {
    this.showing = on;
    if (on) {
      this.whole();
    } else {
      // The next frame is whole. Do not retain two full-size buffers per hidden tab.
      this.context = null;
      this.previous = null;
    }
  }

  blank(on) {
    if (on === this.white) return;
    this.white = on;
    if (!on && !this.picture) this.resize(this);
    else this.whole();
  }

  seen(number) {
    if (!this.waiting || number !== this.number) return;
    this.waiting = false;
    this.schedule();
  }

  whole() {
    this.force = true;
    this.dirty = { x: 0, y: 0, w: this.width, h: this.height };
    this.schedule();
  }

  // Chrome viewport CSS coordinates. The browser fills its window.
  painted({ left, top, right, bottom }) {
    if (this.closed || !this.showing || this.white || !this.picture || !(right > left && bottom > top)) return;
    if (![left, top, right, bottom].every(Number.isFinite)) return;
    const scale = this.page.win.devicePixelRatio;
    let x = Math.max(0, Math.floor(left * scale));
    let y = Math.max(0, Math.floor(top * scale));
    let endX = Math.min(this.width, Math.ceil(right * scale));
    let endY = Math.min(this.height, Math.ceil(bottom * scale));
    if (!(endX > x && endY > y)) return;
    // One snapshot and one rectangle per message, including damage accumulated while the reader owns the picture.
    const old = this.dirty;
    if (old) {
      x = Math.min(x, old.x);
      y = Math.min(y, old.y);
      endX = Math.max(endX, old.x + old.w);
      endY = Math.max(endY, old.y + old.h);
    }
    this.dirty = { x, y, w: endX - x, h: endY - y };
    this.schedule();
  }

  schedule() {
    if (this.closed || !this.picture || !this.showing || !this.dirty || this.waiting || this.scheduled) return;
    this.scheduled = true;
    Services.tm.dispatchToMainThread(() => {
      this.scheduled = false;
      if (this.closed || !this.picture || !this.showing || this.waiting) return;
      try {
        this.publish();
      } catch (error) {
        this.fail(error);
      }
    });
  }

  publish() {
    const { width, height } = this;
    let dirty = this.dirty;
    this.dirty = null;
    if (this.white) {
      this.picture.white(width, height);
    } else {
      const win = this.page.win;
      if (!this.context) {
        const canvas = win.document.createElementNS('http://www.w3.org/1999/xhtml', 'canvas');
        canvas.width = width;
        canvas.height = height;
        this.context = canvas.getContext('2d', { alpha: false, willReadFrequently: true });
      }
      const pen = this.context;
      const scale = win.devicePixelRatio;
      pen.setTransform(scale, 0, 0, scale, 0, 0);
      const flags = pen.DRAWWINDOW_DRAW_VIEW | pen.DRAWWINDOW_USE_WIDGET_LAYERS | pen.DRAWWINDOW_DRAW_CARET;
      const { x, y, w, h } = dirty;
      // drawWindow places the requested region at the canvas origin and skips extents smaller than one CSS pixel.
      pen.drawWindow(win, x / scale, y / scale, Math.max(1, w / scale), Math.max(1, h / scale), 'white', flags);
      const data = pen.getImageData(0, 0, w, h).data;
      const words = new Uint32Array(data.buffer, data.byteOffset, w * h);
      if (this.force) {
        this.previous = words.slice();
      } else {
        dirty = changes(this.previous, words, width, dirty);
        if (!dirty) return;
      }
      this.picture.write(words.subarray(0, dirty.w * dirty.h), width, dirty);
    }
    this.force = false;
    this.waiting = true;
    this.page.send('frame', { number: ++this.number, width, height, ...dirty });
  }

  fail(error) {
    this.release();
    this.page.fail(String(error));
  }

  close() {
    if (this.closed) return;
    this.closed = true;
    this.page.win.removeEventListener('MozAfterPaint', this.afterPaint);
    this.release();
  }

  release() {
    this.context = null;
    this.previous = null;
    this.picture?.close();
    this.picture = null;
  }
}
