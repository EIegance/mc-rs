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
    for (w, h) in mc_core_sizes() {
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

fn mc_core_sizes() -> [(u32, u32); 11] {
    [(1, 1), (2, 1), (1, 2), (3, 1), (1, 3), (2, 2), (3, 2), (4, 2), (3, 3), (4, 3), (4, 4)]
}

// ---------------------------------------------------------------------------------------------------------------- the transparent canvas (EASEL-SHAPES)

fn clear_opts(fit: Fit, filter: Filter, px: u32) -> Options {
    Options { fit, filter, px, background: Background::Clear, ..Options::default() }
}

fn alpha_set(img: &Image) -> std::collections::BTreeSet<u8> {
    img.rgba.as_chunks::<4>().0.iter().map(|p| p[3]).collect()
}

#[test]
fn a_transparent_canvas_keeps_the_pictures_alpha_as_a_cutout() {
    // 8 x 8: the left half red and opaque, the right half clear (with a colour in its hidden RGB), a faint column of 30 % alpha at x = 4
    let src = make(8, 8, |x, _| match x {
        0..=3 => [255, 0, 0, 255],
        4 => [0, 0, 255, 76],
        _ => [0, 255, 0, 0],
    });
    for filter in [Filter::Box, Filter::Nearest] {
        let out = render(&src, (1, 1), &clear_opts(Fit::Stretch, filter, 8)).unwrap();
        assert_eq!((out.width, out.height), (8, 8));
        assert_eq!(alpha_set(&out).into_iter().collect::<Vec<_>>(), [0, 255], "{filter:?}: only wholly there or wholly gone");
        for y in 0..8 {
            assert_eq!(out.pixel(0, y), [255, 0, 0, 255]);
            assert_eq!(out.pixel(3, y), [255, 0, 0, 255]);
            assert_eq!(out.pixel(4, y), [0, 0, 0, 0], "30 % is under the threshold: gone, with RGB 0");
            assert_eq!(out.pixel(7, y), [0, 0, 0, 0], "clear stays clear and loses its hidden colour");
        }
    }
    // the colour of a kept pixel is not dragged towards a clear neighbour (the average is weighted by alpha): 2 source px per target px, one red opaque, one clear green
    let edge = make(2, 1, |x, _| if x == 0 { [200, 0, 0, 255] } else { [0, 255, 0, 0] });
    let out = render(&edge, (1, 1), &Options { fit: Fit::Stretch, px: 1, background: Background::Clear, ..Options::default() }).unwrap();
    assert_eq!(out.pixel(0, 0), [200, 0, 0, 255], "50 % covered counts as there, with the opaque colour only");
    // a half transparent source over the threshold is wholly there
    let mostly = solid(4, 4, [10, 20, 30, 200]);
    assert_eq!(render(&mostly, (1, 1), &clear_opts(Fit::Fill, Filter::Box, 4)).unwrap().pixel(1, 1), [10, 20, 30, 255]);
}

#[test]
fn a_transparent_canvas_leaves_letterbox_bars_and_uncovered_parts_clear() {
    // 4 x 2 opaque into 4 x 4: bars above and below are clear, not white
    let src = solid(4, 2, [9, 9, 9, 255]);
    let lb = render(&src, (1, 1), &clear_opts(Fit::Letterbox, Filter::Box, 4)).unwrap();
    assert_eq!((lb.pixel(0, 0), lb.pixel(3, 3)), ([0, 0, 0, 0], [0, 0, 0, 0]));
    assert_eq!((lb.pixel(0, 1), lb.pixel(3, 2)), ([9, 9, 9, 255], [9, 9, 9, 255]));
    // the opaque canvas of the same render is white there
    let white = render(&src, (1, 1), &opts(Fit::Letterbox, Filter::Box, 4)).unwrap();
    assert_eq!(white.pixel(0, 0), [255, 255, 255, 255]);
    // zoomed out on a transparent canvas the picture shrinks into the middle of the painting
    let out = render(&solid(8, 8, [1, 2, 3, 255]), (1, 1), &Options { px: 8, background: Background::Clear, view: View { zoom: 0.5, ..View::default() }, ..Options::default() }).unwrap();
    assert_eq!((out.pixel(0, 0), out.pixel(7, 7), out.pixel(7, 0)), ([0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0]));
    assert_eq!((out.pixel(2, 2), out.pixel(5, 5), out.pixel(2, 5)), ([1, 2, 3, 255], [1, 2, 3, 255], [1, 2, 3, 255]));
    assert_eq!(out.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] == 255).count(), 16, "the middle 4 x 4");
    // and the same zoom on an opaque canvas is held at 1 (the window never leaves the picture)
    let held = render(&solid(8, 8, [1, 2, 3, 255]), (1, 1), &Options { px: 8, view: View { zoom: 0.5, ..View::default() }, ..Options::default() }).unwrap();
    assert!(alpha_set(&held) == std::collections::BTreeSet::from([255u8]) && held.pixel(0, 0) == [1, 2, 3, 255]);
}

#[test]
fn every_size_works_on_a_transparent_canvas_and_a_png_keeps_the_alpha() {
    let src = make(37, 23, |x, y| [(x * 7) as u8, (y * 11) as u8, 5, if (x / 5 + y / 5) % 2 == 0 { 255 } else { 0 }]);
    for (w, h) in mc_core_sizes() {
        for fit in [Fit::Fill, Fit::Letterbox, Fit::Stretch] {
            let out = render(&src, (w, h), &clear_opts(fit, Filter::Box, 16)).unwrap();
            assert_eq!((out.width, out.height), (w * 16, h * 16));
            assert!(out.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255 || *p == [0, 0, 0, 0]), "{w}x{h} {fit:?}");
            assert_eq!(decode_canonical(&encode_png(&out)).as_ref(), Some(&out), "alpha survives the canonical PNG");
        }
    }
    // the map palette limits the kept colours and leaves the gone ones gone
    let o = Options { palette: Palette::MapDither, background: Background::Clear, ..Options::default() };
    let out = render(&src, (2, 2), &o).unwrap();
    let pal = map_palette();
    assert!(out.rgba.as_chunks::<4>().0.iter().all(|p| (p[3] == 0 && p[..3] == [0, 0, 0]) || pal.contains(&[p[0], p[1], p[2]])));
    // the same picture and options give the same bytes
    let a = encode_png(&render(&src, (3, 3), &clear_opts(Fit::Fill, Filter::Box, 32)).unwrap());
    assert_eq!(a, encode_png(&render(&src, (3, 3), &clear_opts(Fit::Fill, Filter::Box, 32)).unwrap()));
}

// ---------------------------------------------------------------------------------------------------------------- crop: pan and zoom

fn frame(sw: u32, sh: u32, tw: u32, th: u32, outside: bool) -> Frame {
    Frame { sw, sh, tw, th, outside }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn the_default_view_is_the_old_centred_crop() {
    // wide picture, square painting: the middle square; tall picture: the middle square
    assert_eq!(frame(400, 200, 16, 16, false).rect(View::default()), (100.0, 0.0, 200.0, 200.0));
    assert_eq!(frame(200, 600, 16, 16, false).rect(View::default()), (0.0, 200.0, 200.0, 200.0));
    // a 3 x 2 painting out of a square picture
    let (x, y, w, h) = frame(300, 300, 48, 32, false).rect(View::default());
    assert!(near(x, 0.0) && near(w, 300.0) && near(h, 200.0) && near(y, 50.0));
}

#[test]
fn panning_follows_the_cursor_and_stops_at_the_pictures_edges() {
    let f = frame(400, 200, 16, 16, false); // window 200 x 200 in a 400 x 200 picture: free along x only
    let v = View::default();
    // dragging the cursor a quarter of the preview to the right moves the picture with it: the window moves left by 50 px
    let right = f.panned(v, 0.25, 0.0);
    assert!(near(f.rect(right).0, 50.0), "{:?}", f.rect(right));
    // dragging up/down changes nothing (the window is as tall as the picture)
    assert_eq!(f.rect(f.panned(v, 0.0, 0.9)).1, 0.0);
    // far past the edge: held at the edge, never outside the picture
    for du in [1.0, 5.0, -1.0, -50.0] {
        let (x, _, w, _) = f.rect(f.panned(v, du, 0.0));
        assert!(x >= 0.0 && x + w <= 400.0 + 1e-9, "du {du}: x {x}");
    }
    assert!(near(f.rect(f.panned(v, 50.0, 0.0)).0, 0.0) && near(f.rect(f.panned(v, -50.0, 0.0)).0, 200.0));
    // two small drags are one drag of the sum while inside the picture
    let a = f.panned(f.panned(v, 0.1, 0.0), 0.1, 0.0);
    assert!(near(f.rect(a).0, 100.0 - 40.0), "{:?}", f.rect(a));
    // bad numbers do not poison the view
    let nan = f.panned(v, f64::NAN, f64::INFINITY);
    assert!(f.rect(nan).0.is_finite() && f.rect(nan).1.is_finite());
}

#[test]
fn the_wheel_zooms_around_the_cursor_and_is_clamped() {
    let f = frame(400, 400, 16, 16, false);
    let v = View::default();
    // zooming in 2x about the middle: the window halves, centred
    let z = f.zoomed(v, 2.0, 0.5, 0.5);
    let (x, y, w, h) = f.rect(z);
    assert!(near(w, 200.0) && near(h, 200.0) && near(x, 100.0) && near(y, 100.0));
    // about the top left corner of the preview: the window keeps its corner (clamped to the picture), the point under the cursor stays put
    let z = f.zoomed(v, 2.0, 0.0, 0.0);
    let (x, y, w, _) = f.rect(z);
    assert!(near(x, 0.0) && near(y, 0.0) && near(w, 200.0));
    // about an inner point: the source point under the cursor is the same before and after
    let start = f.zoomed(v, 4.0, 0.5, 0.5); // window 100 x 100 at (150, 150)
    let (x0, y0, w0, h0) = f.rect(start);
    let (u, vv) = (0.3, 0.8);
    let (px, py) = (x0 + u * w0, y0 + vv * h0);
    let out = f.zoomed(start, 1.5, u, vv);
    let (x1, y1, w1, h1) = f.rect(out);
    assert!(near(w1, w0 / 1.5) && near(h1, h0 / 1.5));
    assert!(near(x1 + u * w1, px) && near(y1 + vv * h1, py), "the point under the cursor stays under it");
    // zooming out undoes it
    let back = f.zoomed(out, 1.0 / 1.5, u, vv);
    let (x2, y2, w2, _) = f.rect(back);
    assert!(near(x2, x0) && near(y2, y0) && near(w2, w0));
    // the limits: never below 1 on an opaque canvas, never above ZOOM_MAX, however many notches
    let mut t = v;
    for _ in 0..200 {
        t = f.zoomed(t, 1.1, 0.7, 0.2);
    }
    assert!(near(t.zoom, ZOOM_MAX));
    for _ in 0..400 {
        t = f.zoomed(t, 0.9, 0.7, 0.2);
    }
    assert!(near(t.zoom, 1.0), "{t:?}");
    let (x, y, w, h) = f.rect(t);
    assert!(near(x, 0.0) && near(y, 0.0) && near(w, 400.0) && near(h, 400.0), "fully zoomed out the window is the whole fill crop");
    // a transparent canvas zooms out to a quarter
    let c = frame(400, 400, 16, 16, true);
    let mut t = v;
    for _ in 0..200 {
        t = c.zoomed(t, 0.9, 0.5, 0.5);
    }
    assert!(near(t.zoom, ZOOM_MIN_CLEAR));
    let (x, _, w, _) = c.rect(t);
    assert!(near(w, 1600.0) && near(x, -600.0), "the picture sits in the middle of a window four times as large");
    // the window always stays inside the picture on an opaque canvas, for every zoom and pan
    for zoom in [1.0, 1.3, 2.0, 7.9, 100.0, -3.0, f64::NAN] {
        for pan in [-1.0, 0.0, 0.37, 1.0, 9.0] {
            let (x, y, w, h) = f.rect(View { zoom, pan_x: pan, pan_y: pan });
            assert!(x >= -1e-9 && y >= -1e-9 && x + w <= 400.0 + 1e-9 && y + h <= 400.0 + 1e-9, "{zoom} {pan}");
        }
    }
}

#[test]
fn the_view_decides_what_the_painting_shows() {
    // 4 x 1 picture: red green blue white; a 1 x 1 painting at 1 px shows a 1 x 1 window of it (nearest: the pixel under the window's middle)
    let src = make(4, 1, |x, _| [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [255, 255, 255, 255]][x as usize]);
    let at = |view: View| render(&src, (1, 1), &Options { px: 1, filter: Filter::Nearest, view, ..Options::default() }).unwrap().pixel(0, 0);
    assert_eq!(at(View::default()), [0, 0, 255, 255], "window 1.5..2.5, middle 2.0");
    assert_eq!(at(View { zoom: 1.0, pan_x: 0.0, pan_y: 0.5 }), [255, 0, 0, 255], "window 0..1");
    assert_eq!(at(View { zoom: 1.0, pan_x: 1.0, pan_y: 0.5 }), [255, 255, 255, 255], "window 3..4");
    assert_eq!(at(View { zoom: 2.0, pan_x: 0.0, pan_y: 0.5 }), [255, 0, 0, 255], "window 0..0.5");
}

/// A PNG file with an IHDR of `w` x `h` (8-bit RGBA) and one tiny IDAT.
fn header_only_png(w: u32, h: u32) -> Vec<u8> {
    let mut c = 0xFFFF_FFFFu32;
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    for b in b"IHDR".iter().chain(ihdr.iter()) {
        c ^= *b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    out.extend_from_slice(&13u32.to_be_bytes());
    out.extend_from_slice(b"IHDR");
    out.extend_from_slice(&ihdr);
    out.extend_from_slice(&(!c).to_be_bytes());
    // a one-byte-ish IDAT: the decoder reads the header chunks up to the first image data
    out.extend_from_slice(&[0, 0, 0, 2, b'I', b'D', b'A', b'T', 0x78, 0x01, 0xec, 0x1a, 0x7e, 0xd2]);
    out
}

#[test]
fn a_canonical_png_whose_header_claims_a_huge_picture_is_refused_before_allocating() {
    let t = std::time::Instant::now();
    for (w, h) in [(100_000, 100_000), (1025, 1), (1, 1025), (i32::MAX as u32, 1)] {
        assert!(decode_canonical(&header_only_png(w, h)).is_none(), "{w}x{h}");
    }
    assert!(t.elapsed().as_secs() < 2);
    // the biggest real painting (16 blocks x 64 px) is not caught by the cap
    let big = solid(MAX_CANONICAL_DIM, 64, [1, 2, 3, 255]);
    assert_eq!(decode_canonical(&encode_png(&big)), Some(big));
}
