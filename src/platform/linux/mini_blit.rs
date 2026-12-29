// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Bounded-scratch RGBA presentation for allocation-frugal GTK windows.

use crate::platform::portable::FrameBuffer;
use gtk::cairo;

const STRIPE_ROWS: u32 = 16;

std::thread_local! {
    static STRIPE: core::cell::RefCell<Option<(cairo::ImageSurface, u32, u32)>> =
        const { core::cell::RefCell::new(None) };
}

pub(crate) fn blit_rgba(context: &cairo::Context, frame: &FrameBuffer) {
    let geometry = frame.geometry();
    if geometry.width == 0 || geometry.height == 0 {
        return;
    }
    let rows = geometry.height.min(STRIPE_ROWS);
    let Ok(stride) = cairo::Format::Rgb24.stride_for_width(geometry.width) else {
        log::error!("[linux] mini GTK: Cairo rejected frame width {}", geometry.width);
        return;
    };
    let Ok(width) = i32::try_from(geometry.width) else {
        log::error!("[linux] mini GTK: frame width exceeds Cairo limits");
        return;
    };
    STRIPE.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.as_ref().is_none_or(|(_, w, h)| *w != geometry.width || *h != rows) {
            *slot = match cairo::ImageSurface::create(cairo::Format::Rgb24, width, rows as i32) {
                Ok(surface) => Some((surface, geometry.width, rows)),
                Err(error) => {
                    log::error!("[linux] mini GTK: cannot allocate Cairo stripe: {error}");
                    return;
                }
            };
        }
        let Some((surface, _, _)) = slot.as_mut() else {
            return;
        };
        let (first, last) = match context.clip_extents() {
            Ok((_, top, _, bottom)) => (
                top.floor().max(0.0).min(geometry.height as f64) as u32,
                bottom.ceil().max(0.0).min(geometry.height as f64) as u32,
            ),
            Err(error) => {
                log::error!("[linux] mini GTK: cannot query Cairo clip: {error}");
                return;
            }
        };
        let mut y = first;
        while y < last {
            let count = rows.min(last - y);
            {
                let mut data = match surface.data() {
                    Ok(data) => data,
                    Err(error) => {
                        log::error!("[linux] mini GTK: cannot access Cairo stripe: {error}");
                        return;
                    }
                };
                let source = frame.frame();
                for row in 0..count as usize {
                    let from = (y as usize + row) * geometry.stride;
                    let to = row * stride as usize;
                    for x in 0..geometry.width as usize {
                        let input = from + x * 4;
                        let output = to + x * 4;
                        #[cfg(target_endian = "little")]
                        data[output..output + 4].copy_from_slice(&[
                            source[input + 2],
                            source[input + 1],
                            source[input],
                            255,
                        ]);
                        #[cfg(target_endian = "big")]
                        data[output..output + 4].copy_from_slice(&[
                            255,
                            source[input],
                            source[input + 1],
                            source[input + 2],
                        ]);
                    }
                }
            }
            if let Err(error) = context.save() {
                log::error!("[linux] mini GTK: cannot save Cairo state: {error}");
                return;
            }
            context.rectangle(0.0, y as f64, geometry.width as f64, count as f64);
            context.clip();
            let result =
                context.set_source_surface(&*surface, 0.0, y as f64).and_then(|_| context.paint());
            let restored = context.restore();
            if let Err(error) = result.and(restored) {
                log::error!("[linux] mini GTK: cannot paint Cairo stripe: {error}");
                return;
            }
            y += count;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::portable::SurfaceGeometry;

    #[test]
    fn paints_padded_rows_across_stripes_and_obeys_clip() {
        let mut frame = FrameBuffer::new();
        assert!(frame.resize(SurfaceGeometry { width: 2, height: 20, stride: 12 }));
        for row in 0..20 {
            let pixel = row * 12;
            frame.frame_mut()[pixel..pixel + 8]
                .copy_from_slice(&[row as u8, 10, 20, 255, 30, row as u8, 40, 255]);
        }
        let mut surface = cairo::ImageSurface::create(cairo::Format::Rgb24, 2, 20).unwrap();
        let context = cairo::Context::new(&surface).unwrap();
        context.rectangle(0.0, 1.0, 2.0, 18.0);
        context.clip();
        blit_rgba(&context, &frame);
        drop(context);
        let stride = surface.stride() as usize;
        let pixels = surface.data().unwrap();
        #[cfg(target_endian = "little")]
        {
            assert_eq!(&pixels[stride..stride + 8], &[20, 10, 1, 255, 40, 1, 30, 255]);
            assert_eq!(&pixels[18 * stride..18 * stride + 4], &[20, 10, 18, 255]);
            assert_eq!(&pixels[..4], &[0, 0, 0, 0]);
            assert_eq!(&pixels[19 * stride..19 * stride + 4], &[0, 0, 0, 0]);
        }
        #[cfg(target_endian = "big")]
        {
            assert_eq!(&pixels[stride..stride + 8], &[255, 1, 10, 20, 255, 30, 1, 40]);
            assert_eq!(&pixels[18 * stride..18 * stride + 4], &[255, 18, 10, 20]);
            assert_eq!(&pixels[..4], &[0, 0, 0, 0]);
            assert_eq!(&pixels[19 * stride..19 * stride + 4], &[0, 0, 0, 0]);
        }
    }
}
