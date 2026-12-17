pub(super) fn encode(image: &image::RgbaImage, alpha: bool) -> (Vec<u8>, Vec<u8>) {
    let stride = (image.width() as usize).div_ceil(32) * 4;
    let mut mask = if alpha {
        vec![]
    } else {
        vec![0; stride * image.height() as usize]
    };
    let mut rgb = Vec::with_capacity(image.len());
    for (x, y, p) in image.enumerate_pixels() {
        let [r, g, b, a] = p.0;
        if alpha {
            let mul = |v: u8| ((v as u16 * a as u16 + 127) / 255) as u8;
            rgb.extend([mul(b), mul(g), mul(r), a]);
        } else {
            if a >= 128 {
                mask[y as usize * stride + x as usize / 8] |= 1 << (x % 8);
            }
            rgb.extend([b, g, r, 0]);
        }
    }
    (rgb, mask)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn x11_alpha_and_padded_silhouette() {
        let mut im = image::RgbaImage::new(33, 2);
        im.put_pixel(0, 0, image::Rgba([255, 64, 16, 128]));
        im.put_pixel(7, 0, image::Rgba([255, 0, 0, 127]));
        im.put_pixel(32, 1, image::Rgba([30, 40, 50, 255]));
        let (rgb, mask) = encode(&im, true);
        assert!(mask.is_empty());
        assert_eq!(&rgb[..4], &[8, 32, 128, 128]);
        let (rgb, mask) = encode(&im, false);
        assert_eq!(&rgb[..4], &[16, 64, 255, 0]);
        assert_eq!(mask, [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0]);
    }
}
