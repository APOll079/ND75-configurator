//! Drawing a [`Job`]: local sources are read on the spot, weather is
//! fetched and kept by the caller (the USB thread or the helper).
use super::info::{self, CalView};
use super::raster::Canvas;
use super::themes::Colors;
use super::weather;
use super::widgets::{self, WeatherData, WeatherView};
use super::{sources, Job, JobMode, Place};
use chrono::Local;

/// What the local screens draw from. There is nothing to carry between
/// draws now, but the callers keep one around.
#[derive(Default)]
pub struct Live;

/// Something fetched over the network.
pub enum Remote {
    Weather(WeatherData, Place),
}

pub fn is_remote(job: &Job) -> bool {
    matches!(job.mode, JobMode::Weather)
}

pub fn fetch_remote(job: &Job, known: Option<Place>) -> Result<Remote, String> {
    weather::fetch(job.location.trim(), job.unit, known).map(|(d, p)| Remote::Weather(d, p))
}

/// What goes to the screen: one picture, or the frames of an animation.
pub struct Frames {
    /// All frames after each other, RGBA.
    pub rgba: Vec<u8>,
    /// Wait after each frame (0 for a single picture).
    pub delays: Vec<u8>,
}

/// Frames of an animated colour theme, and the wait after each. The colours
/// go round once in about four seconds, like the preview.
pub const ANIM_FRAMES: usize = 40;
pub const ANIM_DELAY: u8 = 100;

impl Frames {
    pub fn one(c: Canvas) -> Self {
        Self {
            rgba: c.rgba,
            delays: vec![0],
        }
    }

    pub fn from_canvases(list: Vec<Canvas>, delay: u8) -> Self {
        if list.len() == 1 {
            return Self::one(list.into_iter().next().unwrap());
        }
        Self {
            delays: vec![delay; list.len()],
            rgba: list.into_iter().flat_map(|c| c.rgba).collect(),
        }
    }
}

/// Draw a job for the USB thread and the helper. `remote` is the fetched
/// weather. With the job's animation on, the frames are the colours
/// going round; the content is drawn the same in each (the clock for one
/// moment).
pub fn job_frames(live: &mut Live, job: &Job, remote: Option<&Remote>) -> Option<Frames> {
    let now = Local::now().naive_local();
    let mut draw = |c: &Colors| -> Option<Canvas> {
        match (job.mode, remote) {
            (JobMode::Clock, _) => Some(widgets::render_clock(now, c, &job.clock)),
            (_, Some(Remote::Weather(d, _))) => {
                Some(widgets::render_weather(WeatherView::Data(d), c, job.page))
            }
            _ if is_remote(job) => None,
            _ => live.render(job, c),
        }
    };
    if !job.animating() {
        return draw(&job.colors()).map(Frames::one);
    }
    let list: Option<Vec<Canvas>> = (0..ANIM_FRAMES)
        .map(|i| draw(&job.colors_at(i as f32 / ANIM_FRAMES as f32)))
        .collect();
    list.map(|l| Frames::from_canvases(l, ANIM_DELAY))
}

impl Live {
    pub fn new() -> Self {
        Self
    }

    /// Draw a job that needs no network.
    pub fn render(&mut self, job: &Job, c: &Colors) -> Option<Canvas> {
        let now = Local::now().naive_local();
        Some(match job.mode {
            JobMode::Clock => widgets::render_clock(now, c, &job.clock),
            JobMode::Weather => return None,
            JobMode::Calendar => {
                if job.x.calendar.trim().is_empty() {
                    return Some(info::message(c, "NEXT EVENT", "Choose a calendar file"));
                }
                match sources::calendar(&job.x.calendar, now) {
                    Ok(Some(e)) => info::render_calendar(CalView::Event(&e), now, c),
                    Ok(None) => info::render_calendar(CalView::None, now, c),
                    Err(e) => info::render_calendar(CalView::Error(&e), now, c),
                }
            }
            JobMode::Mail => {
                let n = (!job.x.mail.trim().is_empty())
                    .then(|| sources::unread_mail(&sources::expand(&job.x.mail)))
                    .flatten();
                info::render_mail(n, c)
            }
        })
    }
}
