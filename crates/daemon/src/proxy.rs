use std::{
    fs::{self, OpenOptions},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use windows::{
    Win32::{Media::MediaFoundation::*, System::Com::StructuredStorage::PROPVARIANT},
    core::{GUID, Interface, PCWSTR},
};

use crate::video::{self, MediaRuntime};

const MIN_CACHE_BYTES: u64 = 1_024;
const NO_EVENTS_AVAILABLE: i32 = 0xC00D_3E80u32 as i32;

#[derive(Clone, Debug)]
pub(crate) struct Job {
    pub wallpaper_id: String,
    pub source: PathBuf,
    pub cache: PathBuf,
    pub width: u32,
    pub height: u32,
    pub fps: f32,
}

pub(crate) struct Plan {
    pub playback_path: PathBuf,
    pub job: Option<Job>,
}

#[allow(dead_code)]
pub(crate) fn fit_bounds(width: u32, height: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let scale = (max_w as f64 / width.max(1) as f64)
        .min(max_h as f64 / height.max(1) as f64)
        .min(1.0);
    (
        ((width as f64 * scale).floor() as u32) & !1,
        ((height as f64 * scale).floor() as u32) & !1,
    )
}

pub(crate) fn plan(
    wallpaper_id: &str,
    source: &Path,
    source_width: u32,
    source_height: u32,
    target_width: u32,
    target_height: u32,
    fps: Option<f32>,
) -> Option<Plan> {
    let (cache, width, height) = lumenwall_shared::playback_cache::proxy_path(
        source,
        [source_width, source_height],
        [target_width, target_height],
    )?;
    let fps = fps
        .filter(|rate| rate.is_finite())
        .unwrap_or(30.0)
        .clamp(1.0, 60.0);
    let job = Job {
        wallpaper_id: wallpaper_id.to_owned(),
        source: source.to_owned(),
        cache: cache.clone(),
        width,
        height,
        fps,
    };
    let ready = fs::metadata(&cache)
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() > MIN_CACHE_BYTES);
    Some(Plan {
        playback_path: if ready { cache } else { source.to_owned() },
        job: (!ready).then_some(job),
    })
}

pub(crate) fn build(job: &Job) -> Result<()> {
    if fs::metadata(&job.cache)
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() > MIN_CACHE_BYTES)
    {
        return Ok(());
    }
    let _runtime = MediaRuntime::start().context("Initialize Media Foundation proxy worker")?;
    let directory = job
        .cache
        .parent()
        .context("Proxy cache has no parent directory")?;
    fs::create_dir_all(directory)?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let stem = job
        .cache
        .file_stem()
        .and_then(|value| value.to_str())
        .context("Proxy cache name is not valid Unicode")?;
    let temporary = directory.join(format!("{stem}.partial-{}-{nonce}.mp4", std::process::id()));

    let result = (|| {
        encode(job, &temporary)?;
        let size = fs::metadata(&temporary)
            .context("Media Foundation did not produce a proxy file")?
            .len();
        if size <= MIN_CACHE_BYTES {
            bail!("Media Foundation produced an empty proxy file.");
        }
        OpenOptions::new()
            .write(true)
            .open(&temporary)
            .context("Open the encoded proxy for flushing")?
            .sync_all()
            .context("Flush the encoded proxy")?;
        video::validate_proxy_with_runtime(&temporary, (job.width, job.height))?;
        if job.cache.exists() {
            fs::remove_file(&job.cache).context("Remove an incomplete cached proxy")?;
        }
        fs::rename(&temporary, &job.cache).context("Install the verified playback proxy")?;
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn encode(job: &Job, output: &Path) -> Result<()> {
    let source_url = video::file_url(&job.source)?;
    let output_wide: Vec<u16> = output.as_os_str().encode_wide().chain([0]).collect();

    // SAFETY: COM/MF and null-terminated paths stay live on this worker for each call.
    unsafe {
        let resolver = MFCreateSourceResolver()?;
        let mut object_type = MF_OBJECT_INVALID;
        let mut object = None;
        resolver.CreateObjectFromURL(
            &source_url,
            MF_RESOLUTION_MEDIASOURCE.0 as u32,
            None,
            &mut object_type,
            &mut object,
        )?;
        let source: IMFMediaSource = object
            .context("Media Foundation did not return a media source")?
            .cast()?;

        let profile = MFCreateTranscodeProfile()?;
        let mut video_attributes = None;
        MFCreateAttributes(&mut video_attributes, 8)?;
        let video_attributes = video_attributes.context("Create H.264 profile attributes")?;
        video_attributes.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
        video_attributes.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Main.0 as u32)?;
        video_attributes.SetUINT64(
            &MF_MT_FRAME_SIZE,
            (u64::from(job.width) << 32) | u64::from(job.height),
        )?;
        let frame_rate_num = (job.fps * 1_000.0).round() as u32;
        video_attributes.SetUINT64(&MF_MT_FRAME_RATE, (u64::from(frame_rate_num) << 32) | 1_000)?;
        video_attributes.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)?;
        video_attributes.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        let pixels = u64::from(job.width) * u64::from(job.height);
        let bitrate = if pixels <= 1280 * 720 && job.fps < 50.0 {
            10_000_000
        } else if job.fps >= 50.0 || pixels > 1920 * 1080 {
            24_000_000
        } else {
            16_000_000
        };
        video_attributes.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
        profile.SetVideoAttributes(&video_attributes)?;

        let mut audio_attributes = None;
        MFCreateAttributes(&mut audio_attributes, 7)?;
        let audio_attributes = audio_attributes.context("Create AAC profile attributes")?;
        audio_attributes.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
        audio_attributes.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        audio_attributes.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000)?;
        audio_attributes.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        audio_attributes.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
        audio_attributes.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 1)?;
        audio_attributes.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)?;
        profile.SetAudioAttributes(&audio_attributes)?;

        let mut container_attributes = None;
        MFCreateAttributes(&mut container_attributes, 1)?;
        let container_attributes =
            container_attributes.context("Create MP4 container attributes")?;
        container_attributes
            .SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
        profile.SetContainerAttributes(&container_attributes)?;

        let topology = MFCreateTranscodeTopology(&source, PCWSTR(output_wide.as_ptr()), &profile)
            .context("Build the Media Foundation transcode topology")?;
        let session = MFCreateMediaSession(None)?;
        session.SetTopology(0, &topology)?;
        let start_position: PROPVARIANT = std::mem::zeroed();
        session.Start(&GUID::zeroed(), &start_position)?;

        let transcode_result = wait_for_encoding(&session);
        let _ = session.Close();
        let _ = session.Shutdown();
        let _ = source.Shutdown();
        transcode_result
    }
}

fn wait_for_encoding(session: &IMFMediaSession) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(60 * 60);
    let mut ended = false;
    loop {
        if Instant::now() >= deadline {
            bail!("Timed out while Media Foundation was building the playback proxy.");
        }
        // SAFETY: The session is live; NO_WAIT only polls its event queue.
        let event = match unsafe { session.GetEvent(MF_EVENT_FLAG_NO_WAIT) } {
            Ok(event) => event,
            Err(error) if error.code().0 == NO_EVENTS_AVAILABLE => {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        // SAFETY: The event's COM reference stays alive while reading its fields.
        let event_type = unsafe { event.GetType()? };
        let status = unsafe { event.GetStatus()? };
        status
            .ok()
            .context("Media Foundation reported an encoding failure")?;

        if event_type == MEError.0 as u32 {
            bail!("Media Foundation reported an encoding error.");
        }
        if event_type == MESessionEnded.0 as u32 {
            ended = true;
            // SAFETY: The session ended before Close.
            unsafe { session.Close()? };
        } else if event_type == MESessionClosed.0 as u32 {
            if ended {
                return Ok(());
            }
            bail!("Media Foundation closed the transcode session before encoding finished.");
        }
    }
}
