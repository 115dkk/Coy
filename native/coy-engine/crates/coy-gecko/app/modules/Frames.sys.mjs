import { setTimeout, clearTimeout } from 'resource://gre/modules/Timer.sys.mjs';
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
      this.move = this.libc.declare('memmove', ctypes.default_abi, ptr, ptr, ptr, size);
      this.compare = this.libc.declare('memcmp', ctypes.default_abi, int, ptr, ptr, size);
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

  writeScroll(previous, words, width, height, estimate) {
    // Use offsets only to find a possible translation. A band is reused ONLY
    // if every pixel matches this single widget snapshot, including fixed layers.
    if (!this.compare(previous, words, words.byteLength)) return false;
    const mid = height >>> 1;
    const center = mid * width + (width >>> 2);
    const matches = dy => {
      if (!dy || Math.abs(dy) >= mid || height < 8) return false;
      for (let k = 0; k < 48; ++k) {
        const i = center + (k % 4) * width + ((k * 331) % Math.max(1, width >>> 1));
        if (previous[i + dy * width] !== words[i]) return false;
      }
      return true;
    };
    // An extent and the snapshot need not be from the same compositor tick.
    let dy = matches(estimate) ? estimate : 0;
    if (!dy) for (let d = 1; d < mid; ++d) {
      if (matches(d)) { dy = d; break; }
      if (matches(-d)) { dy = -d; break; }
    }
    const from = Math.max(0, dy), to = Math.max(0, -dy), rows = height - Math.abs(dy);
    if (dy) this.move(this.pixels.addressOfElement(to * width), this.pixels.addressOfElement(from * width), rows * width * 4);

    // Compare against the immutable previous snapshot, not the file we just moved.
    // Consecutive unmatched bands (including the exposed strip) share one write.
    let first = -1;
    const repair = end => {
      this.write(words.slice(first * width, end * width), width, { x: 0, y: first, w: width, h: end - first });
      first = -1;
    };
    for (let y = 0; y < height;) {
      const end = y < to ? to : y >= to + rows ? height : Math.min(to + rows, y + 32);
      const same = y >= to && end <= to + rows && !this.compare(previous.subarray((y + dy) * width),
        words.subarray(y * width), (end - y) * width * 4);
      if (!same && first < 0) first = y;
      if (same && first >= 0) repair(y);
      y = end;
    }
    if (first >= 0) repair(height);
    return true;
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
    this.afterPaint = () => this.painted();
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
      this.reset();
      this.whole();
    } catch (error) {
      this.fail(error);
    }
  }

  visible(on) {
    this.showing = on;
    if (on && !this.white) {
      // Reactivating the remote docshell does not restore its compositor layers synchronously.
      this.activating = true;
      clearTimeout(this.activationTimer);
      this.activationTimer = setTimeout(() => {
        this.activating = false;
        this.whole();
      }, 40);
    } else if (on) {
      this.whole();
    } else {
      this.reset();
    }
  }

  blank(on) {
    if (on === this.white) return;
    this.white = on;
    this.reset();
    if (!on && !this.picture) this.resize(this);
    else this.whole();
  }

  // Whatever a person does may change something that Gecko tells nobody of, as in a page of another site. So the compositor is asked soon, and
  // not when a page at rest would be asked next.
  input() {
    if (!this.showing || this.white || !this.picture) return;
    this.lookAgain();
    this.watch(3);
  }

  keyInput() {
    if (!this.showing || this.white || !this.picture) return;
    this.inputUntil = ChromeUtils.now() + 65;
    // A key often changes the last edited area again. Sample it once before
    // falling back to the usual full check for damage elsewhere in the view.
    if (this.hint && !this.needsFullCheck) {
      this.fullNext = false;
      this.fullBy = ChromeUtils.now() + 35;
    }
    this.movingUntil = this.inputUntil;
    this.watch(3);
  }

  scrolled({ x, y }) {
    if (this.sy !== undefined && (this.sy !== y || this.sx !== x)) {
      this.scrollUntil = ChromeUtils.now() + 100;
      this.hint = null;
      this.painted();
    }
    this.sx = x;
    this.sy = y;
  }

  seen(number) {
    if (!this.waiting || number !== this.number) return;
    this.waiting = false;
    this.schedule();
  }

  whole() {
    this.force = true;
    this.pending = true;
    this.schedule();
  }

  painted() {
    if (!this.showing || this.white || !this.picture) return;
    this.lookAgain();
    this.pending = true;
    this.schedule();
  }

  // What changes while the window is read cannot be told from what the read itself composites. Nobody tells of a canvas or a video either, so
  // the whole view is read once more when all has been quiet for a moment.
  lookAgain() {
    this.lastLook = ChromeUtils.now() + 250;
  }

  // A window timer can be throttled with the document. This one watches the widget,
  // including video, async scrolling and remote child frames with no DOM paint event.
  watch(delay) {
    clearTimeout(this.timer);
    const utils = this.page.win.windowUtils;
    this.index ??= utils.startFrameTimeRecording();
    this.timer = setTimeout(() => {
      try {
        const composites = utils.stopFrameTimeRecording(this.index).length;
        this.index = utils.startFrameTimeRecording();
        const now = ChromeUtils.now();
        const moving = now < this.movingUntil;
        const last = now >= this.lastLook;
        if (moving || composites || this.needsFullCheck || last) {
          if (last || !moving && !composites) this.fullNext = true;
          // A read may composite once more after its end. That alone is no reason to look again.
          if (last) this.lastLook = Infinity;
          else if (moving || composites && now > this.readUntil) this.lookAgain();
          this.pending = true;
          this.schedule();
        }
        this.watch(moving || composites || ChromeUtils.now() < this.inputUntil ? 3 : Math.min(96, delay * 2));
      } catch (error) {
        this.fail(error);
      }
    }, delay);
  }

  schedule() {
    if (this.closed || !this.picture || !this.showing || this.activating || !this.pending || this.waiting || this.scheduled) return;
    this.scheduled = true;
    Services.tm.dispatchToMainThread(() => {
      this.scheduled = false;
      if (this.closed || !this.picture || !this.showing || this.waiting || this.activating) return;
      try {
        this.publish();
      } catch (error) {
        this.fail(error);
      }
    });
  }

  publish() {
    const { width, height } = this;
    this.pending = false;
    let dirty = { x: 0, y: 0, w: width, h: height };
    if (this.white) {
      this.picture.white(width, height);
    } else {
      const win = this.page.win;
      if (!this.context) {
        // No window presents this canvas. Keep its draws in a local software surface.
        const canvas = win.document.implementation.createHTMLDocument('').createElement('canvas');
        canvas.width = width;
        canvas.height = height;
        this.context = canvas.getContext('2d', { alpha: false, willReadFrequently: true });
      }
      const pen = this.context;
      const scale = win.devicePixelRatio;
      pen.setTransform(scale, 0, 0, scale, 0, 0);
      const flags = pen.DRAWWINDOW_DRAW_VIEW | pen.DRAWWINDOW_USE_WIDGET_LAYERS | pen.DRAWWINDOW_DRAW_CARET;
      const now = ChromeUtils.now();
      // Follow recent damage between full reads. Always check the rest of the view
      // after a burst, even when no other frame comes, and periodically during motion.
      const partial = !this.force && this.hint && !this.fullNext && (!this.needsFullCheck || now < this.fullBy);
      if (partial) dirty = this.hint;
      else this.fullBy = now + 300;
      this.needsFullCheck = !!partial;
      this.fullNext = false;
      const { x, y, w, h } = dirty;
      // drawWindow places the requested region at the canvas origin and skips extents smaller than one CSS pixel.
      pen.drawWindow(win, x / scale, y / scale, Math.max(1, w / scale), Math.max(1, h / scale), 'white', flags);
      // drawWindow synchronously composites the widget itself. Counting those
      // composites as page activity would make reading a still page an endless loop.
      const utils = win.windowUtils;
      if (this.index != null) utils.stopFrameTimeRecording(this.index);
      this.index = utils.startFrameTimeRecording();
      this.readUntil = ChromeUtils.now() + 60;
      const data = pen.getImageData(0, 0, w, h).data;
      const words = new Uint32Array(data.buffer, data.byteOffset, w * h);
      const scroll = !this.force && w === width && h === height && this.scrollUntil > now;
      if (scroll) {
        const dy = Math.round((this.sy - this.frameY) * this.page.browser.fullZoom);
        if (!this.picture.writeScroll(this.previous, words, w, h, dy)) return;
        this.previous = words;
        this.hint = null;
      } else if (this.force) {
        this.previous = words.slice();
      } else {
        dirty = changes(this.previous, words, width, dirty);
        if (!dirty) {
          if (this.needsFullCheck && now >= this.movingUntil) this.fullNext = true;
          return;
        }
        // Leave room for an object to move; a change elsewhere will be found by
        // the next whole read. Never let a page accumulate a list of dirty regions.
        const left = Math.max(0, dirty.x - 32), top = Math.max(0, dirty.y - 32);
        const right = Math.min(width, dirty.x + dirty.w + 32), bottom = Math.min(height, dirty.y + dirty.h + 32);
        this.hint = { x: left, y: top, w: right - left, h: bottom - top };
      }
      this.frameY = this.sy;
      if (!scroll) this.picture.write(words.subarray(0, dirty.w * dirty.h), width, dirty);
      // Keep sampling briefly after a change: another refresh can fall inside the
      // synchronous readback and be indistinguishable from its own composites.
      this.movingUntil = ChromeUtils.now() + 24;
      this.watch(2);
    }
    this.force = false;
    this.waiting = true;
    if (this.page.alone) this.visible(false);
    this.page.send('frame', { number: ++this.number, capture: this.capture, width, height, ...dirty });
    this.capture = undefined;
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

  reset() {
    clearTimeout(this.activationTimer);
    this.activating = false;
    clearTimeout(this.timer);
    this.timer = null;
    // A window that is gone has nothing to stop, and the file still has to be let go.
    try { if (this.index != null) this.page.win.windowUtils.stopFrameTimeRecording(this.index); } catch {}
    this.index = null;
    this.hint = null;
    this.fullNext = this.needsFullCheck = false;
    this.movingUntil = 0;
    this.scrollUntil = 0;
    this.readUntil = 0;
    this.lastLook = Infinity;
    this.frameY = undefined;
    this.context = null;
    this.previous = null;
  }

  release() {
    this.reset();
    this.picture?.close();
    this.picture = null;
  }
}
