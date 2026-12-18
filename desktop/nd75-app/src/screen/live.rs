//! Drawing a [`Job`]: local sources are read on the spot, weather and price
//! are fetched and kept by the caller (the USB thread or the helper).
use super::info::{self, CalView, Load};
use super::raster::Canvas;
use super::themes::Colors;
use super::weather;
use super::widgets::{self, WeatherData, WeatherView};
use super::{sources, Job, JobMode, Place};
use chrono::Local;
use std::time::{Duration, Instant};

/// Counters from the last look, for the screens that show a rate.
#[derive(Default)]
pub struct Live {
    cpu: Option<(u64, u64)>,
    cpu_pct: Option<f32>,
    net: Option<(Instant, u64, u64)>,
    rates: Option<(f64, f64)>,
}

/// Something fetched over the network.
pub enum Remote {
    Weather(WeatherData, Place),
    Price(sources::Price),
}

pub fn is_remote(job: &Job) -> bool {
    matches!(job.mode, JobMode::Weather | JobMode::Price)
}

pub fn fetch_remote(job: &Job, known: Option<Place>) -> Result<Remote, String> {
    match job.mode {
        JobMode::Price => sources::fetch_price(&job.x.coin, &job.x.currency).map(Remote::Price),
        _ => {
            weather::fetch(job.location.trim(), job.unit, known).map(|(d, p)| Remote::Weather(d, p))
        }
    }
}

pub fn render_remote(job: &Job, data: &Remote) -> Canvas {
    match data {
        Remote::Weather(d, _) => {
            widgets::render_weather(WeatherView::Data(d), &job.colors(), job.page)
        }
        Remote::Price(p) => info::render_price(p, &job.colors()),
    }
}

/// Draw a job that needs no network, for the USB thread and the helper.
pub fn render_local(live: &mut Live, job: &Job) -> Option<Canvas> {
    live.render(job, &job.colors(), true)
}

pub fn now_unix() -> i64 {
    Local::now().timestamp()
}

impl Live {
    pub fn new() -> Self {
        Self::default()
    }

    fn sample(&mut self) {
        if let Some((busy, total)) = sources::cpu_times() {
            if let Some((b0, t0)) = self.cpu {
                if total > t0 {
                    self.cpu_pct = Some(100.0 * (busy - b0) as f32 / (total - t0) as f32);
                }
            }
            self.cpu = Some((busy, total));
        }
        if let Some((rx, tx)) = sources::net_bytes() {
            let now = Instant::now();
            if let Some((t0, rx0, tx0)) = self.net {
                let dt = now.duration_since(t0).as_secs_f64();
                if dt > 0.05 {
                    self.rates = Some((
                        rx.saturating_sub(rx0) as f64 / dt,
                        tx.saturating_sub(tx0) as f64 / dt,
                    ));
                }
            }
            self.net = Some((now, rx, tx));
        }
    }

    /// Draw a job that needs no network. With `prime`, a rate screen waits a
    /// moment for a second sample instead of showing dashes first.
    pub fn render(&mut self, job: &Job, c: &Colors, prime: bool) -> Option<Canvas> {
        let now = Local::now().naive_local();
        Some(match job.mode {
            JobMode::Clock => widgets::render_clock(now, c, &job.clock),
            JobMode::Weather | JobMode::Price => return None,
            JobMode::Load | JobMode::Network => {
                if prime && self.cpu.is_none() {
                    self.sample();
                    std::thread::sleep(Duration::from_millis(250));
                }
                self.sample();
                if job.mode == JobMode::Load {
                    info::render_load(
                        &Load {
                            cpu: self.cpu_pct,
                            ram: sources::mem_percent(),
                            gpu: sources::gpu_percent(),
                        },
                        c,
                    )
                } else {
                    info::render_net(self.rates, c)
                }
            }
            JobMode::Temps => info::render_temps(&sources::temperatures(), c),
            JobMode::Playing => info::render_playing(sources::now_playing().as_ref(), c),
            JobMode::Workspace => info::render_workspace(sources::workspace().as_ref(), c),
            JobMode::Timer => info::render_timer(
                &info::timer_view(
                    job.x.timer_kind,
                    job.x.timer_minutes,
                    job.x.timer_started,
                    now_unix(),
                ),
                c,
            ),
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
