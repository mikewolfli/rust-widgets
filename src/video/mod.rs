// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Video module — container format detection, metadata reading, frame extraction, and playback control.
//!
//! # Reachability
//!
//! **State:** Reserved: a standalone, host-driven video engine and decoder family behind
//! `--features video`. No in-crate widget or suite constructs `VideoEngine` — `MediaPlayer`
//! shares only the `core::MediaClock` type, not this module — so the host opens an engine and
//! drives `tick_frame` directly, as `engine.rs` documents on `VideoEngine`.

/// Codec-agnostic decoder interface plus the built-in MJPEG and
/// frame-buffer decoders.
pub mod decoder;
/// Container format sniffing (MP4, WebM, AVI, MJPEG, …).
pub mod format;
/// The decoded-frame type handed to the renderer.
pub mod frame;
/// Title, dimensions, duration, and frame-rate information read from a
/// container without decoding the video stream.
pub mod metadata;
pub mod player;

/// Container-level streaming engine that drives a decoder and manages
/// playback state.
pub mod engine;
#[cfg(feature = "video-codecs")]
pub mod ffmpeg_decoder;

pub use decoder::{FrameBufferDecoder, MjpegDecoder, VideoDecoder};
pub use engine::VideoEngine;
pub use format::ContainerFormat;
pub use frame::VideoFrame;
pub use metadata::VideoMetadata;
pub use player::PlaybackState;

#[cfg(feature = "video-codecs")]
pub use ffmpeg_decoder::{decode_frames, FfmpegDecoder};
