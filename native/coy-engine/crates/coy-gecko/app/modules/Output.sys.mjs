// The shared folder allows writing, not truncation. Rust gives us a fresh empty file.
export function write(path, bytes) {
  return IOUtils.write(path, bytes, { mode: 'append' });
}

export async function picture(page, path, clip, transparent) {
  const { x, y, width, height } = clip ?? await page.actor.sendQuery('viewport');
  const { win, scale } = page;
  const w = Math.round(width * scale);
  const h = Math.round(height * scale);
  if (![x, y, width, height].every(Number.isSafeInteger) || w < 1 || h < 1 || w > 16384 || h > 16384 || w * h > 100000000) {
    throw new Error('Invalid picture bounds');
  }
  await write(path, new Uint8Array(new Uint32Array([w, h]).buffer));
  const canvas = win.document.createElementNS('http://www.w3.org/1999/xhtml', 'canvas');
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  // Keep the canvas small even at three device pixels to one of the document.
  const step = Number.isInteger(scale) ? Math.max(1, Math.floor(8000000 / w / scale)) : height;
  for (let top = 0; top < height; top += step) {
    const rect = new win.DOMRect(x, y + top, width, Math.min(height - top, step));
    const image = await page.context.currentWindowGlobal.drawSnapshot(rect, scale, transparent ? 'transparent' : 'white');
    canvas.width = image.width;
    canvas.height = image.height;
    ctx.drawImage(image, 0, 0);
    image.close();
    const pixels = ctx.getImageData(0, 0, canvas.width, canvas.height);
    await write(path, new Uint8Array(pixels.data.buffer));
  }
}

function ranges(value) {
  if (!value) return [];
  const pairs = value.split(',').map(range => {
    const match = /^(\d+)?(?:\s*-\s*(\d+)?)?$/.exec(range.trim());
    if (!match || !range.trim()) throw new Error('Invalid page range');
    const first = Number(match[1] || 1);
    const last = range.includes('-') ? Number(match[2] || 0x7fffffff) : first;
    if (first < 1 || last < first || last > 0x7fffffff) throw new Error('Invalid page range');
    return [first, last];
  });
  const result = [];
  for (const [first, last] of pairs.sort((a, b) => a[0] - b[0])) {
    if (first <= result.at(-1) + 1) result[result.length - 1] = Math.max(last, result.at(-1));
    else result.push(first, last);
  }
  return result;
}

export async function print(context, path, p) {
  const service = Cc['@mozilla.org/gfx/printsettings-service;1'].getService(Ci.nsIPrintSettingsService);
  const settings = service.createNewPrintSettings();
  const output = Cc['@mozilla.org/network/file-output-stream;1'].createInstance(Ci.nsIFileOutputStream);
  const file = Cc['@mozilla.org/file/local;1'].createInstance(Ci.nsIFile);
  file.initWithPath(path);
  output.init(file, 0x02, 0o600, 0);
  try {
    Object.assign(settings, {
      isInitializedFromPrinter: true, isInitializedFromPrefs: true, printerName: 'Coy', printSilent: true,
      outputFormat: Ci.nsIPrintSettings.kOutputFormatPDF, outputDestination: Ci.nsIPrintSettings.kOutputDestinationStream, outputStream: output,
      paperSizeUnit: Ci.nsIPrintSettings.kPaperSizeInches, paperWidth: p.paperWidth, paperHeight: p.paperHeight,
      usePageRuleSizeAsPaperSize: p.preferCSSPageSize, printBGColors: p.printBackground, printBGImages: p.printBackground,
      shrinkToFit: false, scaling: p.scale,
    });
    for (const side of ['Left', 'Top', 'Right', 'Bottom']) {
      settings[`unwriteableMargin${side}`] = 0;
      settings[`margin${side}`] = p[`margin${side}`];
    }
    for (const side of ['Left', 'Center', 'Right']) settings[`headerStr${side}`] = settings[`footerStr${side}`] = '';
    if (p.landscape) settings.orientation = Ci.nsIPrintSettings.kLandscapeOrientation;
    if (p.pageRanges) settings.pageRanges = ranges(p.pageRanges);
    await context.print(settings);
  } finally {
    output.close();
  }
}
