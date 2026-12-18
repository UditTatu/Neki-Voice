use std::cell::Cell;

use sunbird::plugin::{
   host::{
      defer,
      running_on,
      sleep,
   },
   log::{
      Level,
      write,
   },
   native::{
      call,
      load,
   },
   types::Platform,
   ui::toast,
};

const LIBRARY_URL: &str = match option_env!("NEKI_LIBRARY_URL") {
   Some(url) => url,
   None => "https://github.com/UditTatu/Neki-Voice/releases/download/rust-voice/libneki_voice-macos.dylib",
};
const LIBRARY_SHA256: &str = env!("NEKI_LIBRARY_SHA256");

const STUCK_AFTER_MS: u64 = 5000;

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum DecoyMode {
   #[choice(value = "both", label = "QUIC packet + 1-byte packets (default)")]
   Both,
   #[choice(value = "packet", label = "QUIC packet only")]
   Packet,
   #[choice(value = "bytes", label = "1-byte packets only (Drover's built-in trick)")]
   Bytes,
   #[choice(value = "off", label = "Off (no decoys, for A/B testing)")]
   Off,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "decoyMode",
      title = "Decoy mode",
      description = "What to send before the voice handshake. Changes apply to the next voice connection.",
      default = DecoyMode::Both
   )]
   decoy_mode:  DecoyMode,
   #[setting(
      key = "decoyHost",
      title = "Decoy host",
      description = "Website the generated QUIC decoy pretends to connect to (ignored if ~/.nekivoice/packet.bin exists)",
      default = "www.google.com"
   )]
   decoy_host:  String,
   #[setting(
      key = "decoyDelay",
      title = "Decoy delay",
      description = "Milliseconds to wait between the decoys and the real handshake (0 to 1000)",
      default = 50.0
   )]
   decoy_delay: f64,
   #[setting(
      key = "debugLog",
      title = "Debug log",
      description = "Write relay logs to ~/.nekivoice/relay.log (off = nothing written to disk)",
      default = false
   )]
   debug_log:   bool,
   #[setting(
      key = "stuckWarning",
      title = "Stuck-voice warning",
      description = "Show a toast (once per launch) when a voice connection seems to get nothing back. Off by default: on Phoenix it can show while voice works fine.",
      default = false
   )]
   stuck_warning: bool,
}

// A sleeping task owns its slot until it wakes up. Re-enabling diagnostics
// while it sleeps must not start a second poller.
#[derive(Clone, Copy, Default)]
struct Diagnostics {
   debug: bool,
   warnings: bool,
   warned: bool,
   running: bool,
}

impl Diagnostics {
   fn needed(self) -> bool {
      self.debug || (self.warnings && !self.warned)
   }

   fn configure(&mut self, debug: bool, warnings: bool) -> bool {
      self.debug = debug;
      self.warnings = warnings;
      if self.running || !self.needed() {
         return false;
      }
      self.running = true;
      true
   }

   fn tick(&mut self) -> bool {
      self.running = self.needed();
      self.running
   }

   fn take_warning(&mut self) -> bool {
      if !self.warnings || self.warned {
         return false;
      }
      self.warned = true;
      true
   }
}

thread_local! {
   static DIAGNOSTICS: Cell<Diagnostics> = Cell::default();
   static LIBRARY: Cell<Option<u32>> = const { Cell::new(None) };
}

fn update_diagnostics(change: impl FnOnce(&mut Diagnostics) -> bool) -> bool {
   let mut state = DIAGNOSTICS.get();
   let result = change(&mut state);
   DIAGNOSTICS.set(state);
   result
}

fn say(level: Level, text: &str) {
   write(level, &format!("Neki : {text}"));
}

fn configure(options: &Options) {
   let Some(library) = LIBRARY.get() else {
      return;
   };
   if update_diagnostics(|d| d.configure(options.debug_log, options.stuck_warning)) {
      defer(0, 0);
   }
   let delay = options.decoy_delay.clamp(0.0, 1000.0);
   let host: String = options
      .decoy_host
      .trim()
      .chars()
      .filter(|c| c.is_ascii_graphic())
      .collect();
   let arg = format!(
      "mode={}\nhost={host}\ndelay={delay:.0}\nlog={}",
      options.decoy_mode.as_str(),
      u8::from(options.debug_log),
   );
   if let Err(err) = call(library, "neki_configure", arg.as_bytes()) {
      say(Level::Error, &format!("couldn't apply the decoy settings: {err}"));
   }
}

fn stats(library: u32) -> Option<(u64, u64, u64, u64)> {
   let reply = call(library, "neki_stats", &[]).ok()??;
   let text = String::from_utf8(reply).ok()?;
   let mut numbers = text.split_whitespace().map(|n| n.parse::<u64>().ok());
   Some((
      numbers.next()??,
      numbers.next()??,
      numbers.next()??,
      numbers.next()??,
   ))
}

struct NekiVoice;

#[sunbird_sdk::plugin(
   platform: "macos",
   settings: Options,
   grants: [native],
   description: "Restores Discord voice on networks that block it, by leading the voice connection with decoy packets (macOS)",
   warning: "Loads a native library that sends decoy packets before Discord's voice handshake. Using a modified client violates Discord's Terms of Service.",
   version: "Alpha2",
   author: "Nekimo",
)]
impl Plugin for NekiVoice {
   async fn init() -> Result<(), String> {
      if !matches!(running_on(), Platform::Macos) {
         say(Level::Info, "the native library is built for macOS only, so voice connects directly");
         return Ok(());
      }
      say(Level::Info, "Main system activating Dumbass Mode");
      match load(LIBRARY_URL.to_owned(), LIBRARY_SHA256.to_owned()).await {
         Ok(library) => {
            LIBRARY.set(Some(library));
            configure(&Options::load());
            say(Level::Info, "native library up, decoys lead the next voice connection");
         },
         Err(err) => {
            say(Level::Warn, &format!("native library not loaded, voice connects directly: {err}"));
            toast("Neki-Voice could not load its native library. Voice will connect directly. Check Sunbird for updates.");
         },
      }
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      configure(&options);
   }

   async fn deferred(_tag: u32, _id: u64) {
      let mut checked = 0;
      loop {
         sleep(1000).await;
         if !update_diagnostics(Diagnostics::tick) {
            return;
         }
         let Some(library) = LIBRARY.get() else {
            return;
         };
         let Some((id, up, down, age)) = stats(library) else {
            continue;
         };
         if id == 0 || id == checked || age < STUCK_AFTER_MS {
            continue;
         }
         checked = id;
         if up == 0 || down > 0 {
            continue;
         }
         let mode = Options::load().decoy_mode.as_str();
         say(
            Level::Warn,
            &format!("session {id} sent {up} packets and got nothing back (decoys: {mode})"),
         );
         if update_diagnostics(Diagnostics::take_warning) {
            toast(
               "Neki-Voice: voice packets are going out but nothing is coming back. Check whether you can hear the call before changing settings.",
            );
         }
      }
   }
}
