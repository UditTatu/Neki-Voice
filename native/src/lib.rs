#![allow(clippy::missing_safety_doc, clippy::unnecessary_cast)]

pub mod hooks;
pub mod macho;
pub mod quic;
mod rebind;

use std::{
   fs::{
      self,
      OpenOptions,
   },
   io::Write as _,
   path::PathBuf,
   sync::{
      Mutex,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
   time::{
      SystemTime,
      UNIX_EPOCH,
   },
};

use hooks::{
   CONFIG,
   DEFAULT_HOST,
   Mode,
   lock,
};

pub type ReplyFn = unsafe extern "C" fn(slot: *mut core::ffi::c_void, bytes: *const u8, len: usize);
pub type LogFn = unsafe extern "C" fn(context: usize, level: u32, text: *const u8, len: usize);

#[repr(C)]
pub struct Api {
   pub version: u32,
   pub context: usize,
   pub log:     Option<LogFn>,
}

#[derive(Clone, Copy)]
pub enum Level {
   Error = 0,
   Warn  = 1,
   Info  = 2,
   Debug = 3,
}

static LOGGER: Mutex<Option<(LogFn, usize)>> = Mutex::new(None);
static FILE_LOG: AtomicBool = AtomicBool::new(false);
const LOG_CAP: u64 = 1_000_000;

pub fn home_path(name: &str) -> PathBuf {
   let home = std::env::var_os("HOME").unwrap_or_else(|| ".".into());
   PathBuf::from(home).join(".nekivoice").join(name)
}

fn utc_stamp() -> String {
   let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64;
   let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
   let z = days + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z - era * 146_097;
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = doy - (153 * mp + 2) / 5 + 1;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = yoe + era * 400 + i64::from(month <= 2);
   format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem / 60 % 60, rem % 60)
}

pub fn say(level: Level, text: &str) {
   let logger = *lock(&LOGGER);
   if let Some((log, context)) = logger {
      unsafe { log(context, level as u32, text.as_ptr(), text.len()) };
   }
   if !FILE_LOG.load(Ordering::Relaxed) {
      return;
   }
   let path = home_path("relay.log");
   if let Some(dir) = path.parent() {
      let _ = fs::create_dir_all(dir);
   }
   if fs::metadata(&path).is_ok_and(|m| m.len() > LOG_CAP) {
      let _ = fs::remove_file(&path);
   }
   if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
      let _ = writeln!(file, "{}  {text}", utc_stamp());
   }
}

#[cfg(not(target_os = "macos"))]
compile_error!("Neki-Voice's native library is macOS only");

fn install() -> bool {
   rebind::install()
}

fn uninstall() {
   rebind::uninstall();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sunbird_native_init(api: *const Api) -> i32 {
   if let Some(api) = unsafe { api.as_ref() }
      && api.version >= 1
   {
      *lock(&LOGGER) = api.log.map(|log| (log, api.context));
   }
   if install() {
      0
   } else {
      clear_preferences();
      -1
   }
}

// Sunbird keeps this library mapped across reloads.
fn clear_preferences() {
   *lock(&LOGGER) = None;
   let mut config = lock(&CONFIG);
   *config = hooks::DEFAULT_CONFIG;
   FILE_LOG.store(false, Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn sunbird_native_unload() {
   uninstall();
   hooks::reset();
   clear_preferences();
}

unsafe fn reply_with(reply: Option<ReplyFn>, slot: *mut core::ffi::c_void, text: &str) {
   if let Some(reply) = reply {
      unsafe { reply(slot, text.as_ptr(), text.len()) };
   }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn neki_configure(
   arg: *const u8,
   len: usize,
   reply: Option<ReplyFn>,
   slot: *mut core::ffi::c_void,
) {
   let bytes = if arg.is_null() { &[][..] } else { unsafe { std::slice::from_raw_parts(arg, len.min(4096)) } };
   let text = String::from_utf8_lossy(bytes);
   {
      let mut config = lock(&CONFIG);
      for line in text.lines() {
         let Some((key, value)) = line.split_once('=') else {
            continue;
         };
         match key {
            "mode" => config.mode = Mode::parse(value),
            "host" => {
               let host = value.trim();
               config.host = if host.is_empty() || host.len() > 255 {
                  DEFAULT_HOST.to_owned()
               } else {
                  host.to_owned()
               };
            },
            "delay" => config.delay_ms = value.trim().parse::<i64>().unwrap_or(50).clamp(0, 1000) as u64,
            "log" => FILE_LOG.store(value == "1", Ordering::Relaxed),
            _ => {},
         }
      }
   }
   unsafe { reply_with(reply, slot, "ok") };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn neki_stats(
   _arg: *const u8,
   _len: usize,
   reply: Option<ReplyFn>,
   slot: *mut core::ffi::c_void,
) {
   let text = match hooks::stats() {
      Some((id, up, down, age)) => format!("{id} {up} {down} {age}"),
      None => "0 0 0 0".to_owned(),
   };
   unsafe { reply_with(reply, slot, &text) };
}
