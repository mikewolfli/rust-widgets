// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

use gtk::cairo;
use std::cell::RefCell;
use std::thread_local;

/// Blits a top-down RGBA frame through a cairo context.
///
/// The paint is restricted to the context's existing clip (intersected with the frame
/// bounds), so a caller whose clip is the expose region composites only that damage.
///
/// `pub(crate)` because the window's tree painter in `platform_impl.rs` presents its frame
/// the same way a mounted surface does, and one blit implementation is what keeps the two
/// from disagreeing about channel order or stride.
pub(crate) fn blit_rgba(context: &cairo::Context, width: u32, height: u32, frame: &[u8]) {
    let stride = cairo::Format::Rgb24.stride_for_width(width);
    let Ok(stride) = stride else {
        log::error!("[linux] canvas: cairo rejected a {width}-pixel stride");
        return;
    };
    let expected = width as usize * height as usize * 4;
    if frame.len() < expected {
        log::error!("[linux] canvas: frame is {} bytes, need {expected}", frame.len());
        return;
    }

    // Present only the damage rectangle this context is clipped to, and convert only those
    // rows. GTK narrows the clip to the exposed region on a `draw` signal, so intersecting it
    // with the surface bounds stops the compositor from painting pixels no one asked for. The
    // frame-to-surface conversion used to cover every row regardless of the clip: a 1px caret
    // blink still walked the whole window's pixels (PL-02). Rows outside the damage band keep
    // their previous contents, which is correct because they are not composited and did not
    // change. An unavailable or empty clip keeps the previous full-frame presentation.
    let mut damage_rows: Option<(usize, usize)> = None;
    if let Ok((clip_x0, clip_y0, clip_x1, clip_y1)) = context.clip_extents() {
        let left = clip_x0.floor().max(0.0);
        let top = clip_y0.floor().max(0.0);
        let right = clip_x1.ceil().min(width as f64);
        let bottom = clip_y1.ceil().min(height as f64);
        if right > left && bottom > top {
            context.new_path();
            context.rectangle(left, top, right - left, bottom - top);
            context.clip();
            let first_row = top as usize;
            let last_row = (bottom as usize).min(height as usize);
            if last_row > first_row {
                damage_rows = Some((first_row, last_row));
            }
        }
    }

    // Cairo wants BGRA on little-endian; the frame is RGBA, so swap while copying.
    // The image surface is retained per thread and only recreated when the frame size changes
    // (G-601): the previous form allocated a whole-window buffer and a new surface every frame.
    BLIT_SURFACE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let stale =
            slot.as_ref().is_none_or(|(surface, cached_width, cached_height, cached_stride)| {
                *cached_width != width as i32
                    || *cached_height != height as i32
                    || *cached_stride != stride
                    || surface.width() != width as i32
                    || surface.height() != height as i32
            });
        if stale {
            *slot = match cairo::ImageSurface::create(
                cairo::Format::Rgb24,
                width as i32,
                height as i32,
            ) {
                Ok(surface) => Some((surface, width as i32, height as i32, stride)),
                Err(error) => {
                    log::error!(
                        "[linux] canvas: cairo could not create the frame surface: {error}"
                    );
                    return;
                }
            };
        }
        let Some((surface, ..)) = slot.as_mut() else {
            return;
        };
        {
            let mut data = match surface.data() {
                Ok(data) => data,
                Err(error) => {
                    log::error!(
                        "[linux] canvas: cairo could not borrow the frame surface: {error}"
                    );
                    return;
                }
            };
            let data: &mut [u8] = &mut data;
            let (first_row, last_row) = match damage_rows {
                Some((first, last)) => (first, last),
                None => (0, height as usize),
            };
            for y in first_row..last_row {
                let row = y * stride as usize;
                let source_row = y * width as usize * 4;
                for x in 0..width as usize {
                    let source = source_row + x * 4;
                    let target = row + x * 4;
                    data[target] = frame[source + 2];
                    data[target + 1] = frame[source + 1];
                    data[target + 2] = frame[source];
                    data[target + 3] = 255;
                }
            }
        }
        // The data copy above is top-down; cairo's origin is top-left too, so no
        // transform is needed beyond painting at the origin.
        // Both cairo calls can fail, and a failed blit leaves the window showing the
        // previous frame. Report it the same way the surface-creation failure above is
        // reported; a bad frame is abandoned rather than terminating the event loop.
        if let Err(error) = context.set_source_surface(&*surface, 0.0, 0.0) {
            log::error!("[linux] canvas: cairo could not set the frame surface: {error}");
            return;
        }
        if let Err(error) = context.paint() {
            log::error!("[linux] canvas: cairo blit failed: {error}");
        }
    });
}

thread_local! {
    /// The reusable cairo image surface behind [`blit_rgba`] (G-601).
    ///
    /// Recreated only when the window size or stride changes, so an ordinary repaint copies
    /// pixels into storage that already exists instead of allocating a whole frame first.
    static BLIT_SURFACE: RefCell<Option<(cairo::ImageSurface, i32, i32, i32)>> =
        const { RefCell::new(None) };
}
