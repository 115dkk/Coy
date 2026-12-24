//! A picture of a window, as a PNG file.
use std::io::Write as _;
use std::path::Path;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

/// `PW_RENDERFULLCONTENT`: also what Windows draws with the graphics card.
const ALL_OF_IT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);

pub fn save(window: isize, path: &Path) {
    let window = HWND(window as *mut _);
    // SAFETY: the window is there, and what is made here is given back below. The bitmap has as many bytes as `pixels`.
    let (width, height, pixels) = unsafe {
        let mut at = RECT::default();
        GetWindowRect(window, &mut at).expect("the window is there");
        let (width, height) = (at.right - at.left, at.bottom - at.top);
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let before = SelectObject(memory, bitmap.into());
        let printed = PrintWindow(window, memory, ALL_OF_IT).as_bool();
        SelectObject(memory, before);
        let mut info = BITMAPINFO {
            // From the top to the bottom, which a negative height says.
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0_u8; width as usize * height as usize * 4];
        let lines = GetDIBits(memory, bitmap, 0, height as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let _ = (DeleteObject(bitmap.into()), DeleteDC(memory), ReleaseDC(None, screen));
        assert!(printed && lines == height, "the window gives no picture");
        (width as u32, height as u32, pixels)
    };
    let (pixels, _) = pixels.as_chunks::<4>();
    assert!(pixels.iter().any(|pixel| *pixel != pixels[0]), "the picture is empty");
    let color = |[blue, green, red, _]: &[u8; 4]| [*red, *green, *blue];
    let rows: Vec<u8> = pixels.chunks_exact(width as usize).flat_map(|row| [0].into_iter().chain(row.iter().flat_map(color))).collect();
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    packed.write_all(&rows).expect("memory takes it");
    // Eight bits for each of red, green and blue.
    let header = [&width.to_be_bytes()[..], &height.to_be_bytes(), &[8, 2, 0, 0, 0]].concat();
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    for (name, data) in [(b"IHDR", header), (b"IDAT", packed.finish().expect("memory takes it")), (b"IEND", Vec::new())] {
        png.extend((data.len() as u32).to_be_bytes());
        let named = [&name[..], &data].concat();
        let mut sum = flate2::Crc::new();
        sum.update(&named);
        png.extend(named);
        png.extend(sum.sum().to_be_bytes());
    }
    std::fs::write(path, png).expect("the folder can be written to");
}
