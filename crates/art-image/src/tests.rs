use super::*;

fn solid(w: u32, h: u32, c: [u8; 4]) -> Image {
    Image::new(w, h, (0..w * h).flat_map(|_| c).collect()).unwrap()
}

/// A picture from a function of (x, y).
fn make(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Image {
    let mut v = Vec::new();
    for y in 0..h {
        for x in 0..w {
            v.extend_from_slice(&f(x, y));
        }
    }
    Image::new(w, h, v).unwrap()
}

fn opts(fit: Fit, filter: Filter, px: u32) -> Options {
    Options { fit, filter, px, ..Options::default() }
}

#[test]
fn every_size_comes_out_at_exactly_blocks_times_pixels_as_a_png_that_reads_back() {
    let src = make(37, 23, |x, y| [(x * 7) as u8, (y * 11) as u8, (x + y) as u8, 255]);
    for (w, h) in [(1, 1), (2, 1), (1, 2), (2, 2), (3, 2), (4, 2), (4, 3), (4, 4)] {
        for px in PX_CHOICES {
            for fit in [Fit::Fill, Fit::Letterbox, Fit::Stretch] {
                let out = render(&src, (w, h), &opts(fit, Filter::Box, px)).unwrap();
                assert_eq!((out.width, out.height), (w * px, h * px));
                assert!(out.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255), "opaque");
                let png = encode_png(&out);
                assert_eq!(decode_canonical(&png).as_ref(), Some(&out), "{w}x{h} at {px}");
                // and the generic decoder reads our own file too
                assert_eq!(decode(&png).unwrap(), out);
            }
        }
    }
}

#[test]
fn the_same_picture_and_options_give_the_same_bytes() {
    let src = make(50, 31, |x, y| [(x * 5 + y) as u8, (y * 9) as u8, (x * y) as u8, 200]);
    for palette in [Palette::Off, Palette::Map, Palette::MapDither] {
        let o = Options { palette, ..Options::default() };
        let a = encode_png(&render(&src, (3, 2), &o).unwrap());
        let b = encode_png(&render(&src, (3, 2), &o).unwrap());
        assert_eq!(a, b, "{palette:?}");
    }
}

#[test]
fn the_box_filter_averages_the_area_under_each_pixel() {
    // 2 x 2 source into one pixel: the mean of 0, 100, 200, 100
    let src = make(2, 2, |x, y| [[0, 100][x as usize] + [0, 100][y as usize], 7, 255, 255]);
    let out = render(&src, (1, 1), &opts(Fit::Stretch, Filter::Box, 1)).unwrap();
    assert_eq!(out.pixel(0, 0), [100, 7, 255, 255]);
    // 4 x 1 source into 2 pixels: pairs
    let src = make(4, 2, |x, _| [[0, 40, 100, 200][x as usize], 0, 0, 255]);
    let out = render(&src, (2, 1), &opts(Fit::Stretch, Filter::Box, 1)).unwrap();
    assert_eq!((out.pixel(0, 0)[0], out.pixel(1, 0)[0]), (20, 150));
    // a non-integer ratio weighs the edge pixels by their part: 3 source pixels into 2: [0, 90, 0] -> (0 + 90/2) / 1.5 = 30 and (90/2 + 0) / 1.5 = 30
    let out = render(&make(3, 3, |x, _| [[0, 90, 0][x as usize], 0, 0, 255]), (1, 1), &opts(Fit::Stretch, Filter::Box, 2)).unwrap();
    assert_eq!((out.pixel(0, 0)[0], out.pixel(1, 1)[0]), (30, 30));
}

#[test]
fn nearest_takes_the_pixel_under_the_middle() {
    let src = make(4, 4, |x, y| [(y * 4 + x) as u8 * 10, 0, 0, 255]);
    let out = render(&src, (1, 1), &opts(Fit::Stretch, Filter::Nearest, 2)).unwrap();
    // target pixel 0 covers source 0..2 (middle 1), pixel 1 covers 2..4 (middle 3)
    assert_eq!((out.pixel(0, 0)[0], out.pixel(1, 0)[0], out.pixel(0, 1)[0], out.pixel(1, 1)[0]), (50, 70, 130, 150));
    // a 16 pixel block of pixel art made twice as big keeps its hard edges
    let art = make(8, 8, |x, _| if x < 4 { [255, 0, 0, 255] } else { [0, 0, 255, 255] });
    let up = render(&art, (1, 1), &opts(Fit::Stretch, Filter::Nearest, 16)).unwrap();
    assert!((0..16).all(|x| up.pixel(x, 5)[2] == if x < 8 { 0 } else { 255 }));
}

#[test]
fn fill_crops_the_middle_and_letterbox_keeps_the_whole_picture() {
    // 4 x 2: red | green green | blue
    let src = make(4, 2, |x, _| [[255, 0, 0, 255], [0, 255, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]][x as usize]);
    let fill = render(&src, (1, 1), &opts(Fit::Fill, Filter::Box, 1)).unwrap();
    assert_eq!(fill.pixel(0, 0), [0, 255, 0, 255], "only the middle two columns");
    // letterbox: 4 x 2 into 4 x 4 pixels: rows 1 and 2 are the picture, rows 0 and 3 the white canvas
    let lb = render(&src, (1, 1), &opts(Fit::Letterbox, Filter::Box, 4)).unwrap();
    assert_eq!((lb.pixel(0, 0), lb.pixel(3, 0), lb.pixel(2, 3)), ([255, 255, 255, 255], [255, 255, 255, 255], [255, 255, 255, 255]));
    assert_eq!((lb.pixel(0, 1), lb.pixel(1, 2), lb.pixel(3, 1)), ([255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]));
    // a tall picture is cut at the top and bottom by Fill, and bars at the sides by Letterbox on a black canvas
    let tall = make(2, 6, |_, y| [(y * 40) as u8, 0, 0, 255]);
    let f = render(&tall, (1, 1), &opts(Fit::Fill, Filter::Box, 1)).unwrap();
    assert_eq!(f.pixel(0, 0)[0], 100, "rows 2 and 3 of 0..=200: (80 + 120) / 2");
    let l = render(&tall, (1, 1), &Options { fit: Fit::Letterbox, px: 6, background: Background::Black, ..Options::default() }).unwrap();
    assert_eq!(l.pixel(0, 0), [0, 0, 0, 255]);
    assert_eq!(l.pixel(2, 0)[0], 0);
    assert_eq!(l.pixel(2, 5)[0], 200);
}

#[test]
fn transparency_is_flattened_over_the_canvas_colour() {
    let clear = solid(5, 5, [200, 10, 10, 0]);
    assert_eq!(render(&clear, (1, 1), &Options::default()).unwrap().pixel(3, 3), [255, 255, 255, 255]);
    let o = Options { background: Background::Black, ..Options::default() };
    assert_eq!(render(&clear, (1, 1), &o).unwrap().pixel(3, 3), [0, 0, 0, 255]);
    let half = solid(5, 5, [200, 100, 0, 128]);
    let p = render(&half, (1, 1), &o).unwrap().pixel(0, 0);
    assert_eq!(p, [100, 50, 0, 255]);
    let solid_px = solid(5, 5, [1, 2, 3, 255]);
    assert_eq!(render(&solid_px, (1, 1), &Options::default()).unwrap().pixel(0, 0), [1, 2, 3, 255]);
}

#[test]
fn the_map_palette_limits_the_colours_and_the_dither_spreads_the_error() {
    let pal = map_palette();
    assert_eq!(pal.len(), 36, "12 distinct base colours at 3 shades");
    let grad = make(64, 64, |x, y| [(x * 4) as u8, (y * 4) as u8, 128, 255]);
    let plain = render(&grad, (1, 1), &Options { palette: Palette::Map, px: 16, ..Options::default() }).unwrap();
    let dith = render(&grad, (1, 1), &Options { palette: Palette::MapDither, px: 16, ..Options::default() }).unwrap();
    for img in [&plain, &dith] {
        assert!(img.rgba.as_chunks::<4>().0.iter().all(|p| pal.contains(&[p[0], p[1], p[2]])));
    }
    assert_ne!(plain, dith);
    let distinct = |img: &Image| img.rgba.as_chunks::<4>().0.iter().map(|p| [p[0], p[1], p[2]]).collect::<std::collections::BTreeSet<_>>().len();
    assert!(distinct(&dith) >= distinct(&plain), "dither uses at least as many palette colours");
    // a palette colour stays itself
    let c = pal[7];
    let one = solid(4, 4, [c[0], c[1], c[2], 255]);
    assert_eq!(render(&one, (1, 1), &Options { palette: Palette::MapDither, ..Options::default() }).unwrap().pixel(5, 5), [c[0], c[1], c[2], 255]);
}

#[test]
fn bad_input_is_an_error_not_a_panic() {
    let src = solid(4, 4, [1, 2, 3, 255]);
    assert_eq!(render(&src, (0, 1), &Options::default()), Err(Error::BadSize));
    assert_eq!(render(&src, (1, 17), &Options::default()), Err(Error::BadSize));
    assert_eq!(render(&src, (1, 1), &Options { px: 0, ..Options::default() }), Err(Error::BadSize));
    assert_eq!(render(&src, (1, 1), &Options { px: 65, ..Options::default() }), Err(Error::BadSize));
    let broken = Image { width: 3, height: 3, rgba: vec![0; 5] };
    assert_eq!(render(&broken, (1, 1), &Options::default()), Err(Error::Empty));
    assert!(Image::new(0, 4, Vec::new()).is_none() && Image::new(2, 2, vec![0; 15]).is_none());
    // a 1 x 1 source and a huge aspect still render
    assert!(render(&solid(1, 1, [9, 9, 9, 255]), (4, 3), &Options { px: 64, ..Options::default() }).is_ok());
    assert!(render(&solid(1, 2000, [9, 9, 9, 255]), (4, 2), &Options::default()).is_ok());
    assert!(render(&solid(2000, 1, [9, 9, 9, 255]), (1, 4), &Options { fit: Fit::Letterbox, ..Options::default() }).is_ok());
}

fn encoded(img: &Image, format: image::ImageFormat) -> Vec<u8> {
    let buf = image::RgbaImage::from_raw(img.width, img.height, img.rgba.clone()).unwrap();
    let mut out = Cursor::new(Vec::new());
    let dynamic = image::DynamicImage::ImageRgba8(buf);
    // (JPEG has no alpha channel)
    let dynamic = if format == image::ImageFormat::Jpeg { image::DynamicImage::ImageRgb8(dynamic.to_rgb8()) } else { dynamic };
    dynamic.write_to(&mut out, format).unwrap();
    out.into_inner()
}

#[test]
fn the_formats_a_player_picks_decode() {
    let src = make(40, 24, |x, y| [(x * 6) as u8, (y * 10) as u8, 90, 255]);
    for format in [image::ImageFormat::Png, image::ImageFormat::Bmp, image::ImageFormat::Gif] {
        let bytes = encoded(&src, format);
        let got = decode(&bytes).unwrap_or_else(|e| panic!("{format:?}: {e}"));
        assert_eq!((got.width, got.height), (40, 24), "{format:?}");
    }
    // PNG and BMP are lossless
    assert_eq!(decode(&encoded(&src, image::ImageFormat::Png)).unwrap(), src);
    // JPEG is lossy: the size and roughly the colours; WebP lossless is exact
    let jpg = decode(&encoded(&src, image::ImageFormat::Jpeg)).unwrap();
    assert_eq!((jpg.width, jpg.height), (40, 24));
    assert!((jpg.pixel(20, 12)[0] as i32 - src.pixel(20, 12)[0] as i32).abs() < 24);
    let webp = decode(&encoded(&src, image::ImageFormat::WebP)).unwrap();
    assert_eq!(webp, src);
    // and straight into a painting
    let out = render(&jpg, (2, 1), &Options::default()).unwrap();
    assert_eq!((out.width, out.height), (32, 16));
}

#[test]
fn hostile_files_are_refused_without_a_panic() {
    assert!(matches!(decode(&[]), Err(Error::Decode(_))));
    assert!(matches!(decode(b"definitely not a picture"), Err(Error::Decode(_))));
    assert!(decode(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, b'I', b'H', b'D', b'R']).is_err(), "a truncated PNG");
    // a BMP that declares 100000 x 100000 pixels
    let mut bmp = vec![b'B', b'M'];
    bmp.extend_from_slice(&54u32.to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&54u32.to_le_bytes());
    bmp.extend_from_slice(&40u32.to_le_bytes());
    bmp.extend_from_slice(&100_000i32.to_le_bytes());
    bmp.extend_from_slice(&100_000i32.to_le_bytes());
    bmp.extend_from_slice(&1u16.to_le_bytes());
    bmp.extend_from_slice(&24u16.to_le_bytes());
    bmp.extend_from_slice(&[0; 24]);
    assert!(matches!(decode(&bmp), Err(Error::TooBig | Error::Decode(_))), "{:?}", decode(&bmp));
    // every prefix of a real file fails or decodes, never panics
    let ok = encoded(&solid(9, 9, [5, 6, 7, 255]), image::ImageFormat::Png);
    for cut in 0..ok.len() {
        let _ = decode(&ok[..cut]);
    }
    assert!(decode_canonical(&ok[..ok.len() / 2]).is_none());
    assert!(matches!(load_file(Path::new("no/such/file.png")), Err(Error::Io(_))));
}
