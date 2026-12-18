pub const DEFAULT_HOST: &str = "www.google.com";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
   Both,
   Packet,
   Bytes,
   Off,
}

impl Mode {
   pub fn parse(value: &str) -> Self {
      match value {
         "packet" => Self::Packet,
         "bytes" => Self::Bytes,
         "off" => Self::Off,
         _ => Self::Both,
      }
   }

   pub fn name(self) -> &'static str {
      match self {
         Self::Both => "both",
         Self::Packet => "packet",
         Self::Bytes => "bytes",
         Self::Off => "off",
      }
   }
}

pub struct Config {
   pub mode:     Mode,
   pub host:     String,
   pub delay_ms: u64,
}

impl Config {
   pub const fn new() -> Self {
      Self {
         mode:     Mode::Both,
         host:     String::new(),
         delay_ms: 50,
      }
   }

   // An omitted log setting leaves the current preference untouched.
   pub fn apply(&mut self, bytes: &[u8]) -> Option<bool> {
      let text = String::from_utf8_lossy(bytes);
      let mut logging = None;
      for line in text.lines() {
         let Some((key, value)) = line.split_once('=') else {
            continue;
         };
         match key {
            "mode" => self.mode = Mode::parse(value),
            "host" => {
               let host = value.trim();
               self.host = if host.is_empty() || host.len() > 255 {
                  DEFAULT_HOST.to_owned()
               } else {
                  host.to_owned()
               };
            },
            "delay" => self.delay_ms = value.trim().parse::<i64>().unwrap_or(50).clamp(0, 1000) as u64,
            "log" => logging = Some(value == "1"),
            _ => {},
         }
      }
      logging
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn defaults_match_the_plugin() {
      let c = Config::new();
      assert_eq!(c.mode, Mode::Both);
      assert_eq!(c.delay_ms, 50);
      assert!(c.host.is_empty());
   }

   #[test]
   fn all_settings_round_trip() {
      let mut c = Config::new();
      for mode in [Mode::Both, Mode::Packet, Mode::Bytes, Mode::Off] {
         let settings = format!("mode={}\nhost=example.com\ndelay=25\nlog=1", mode.name());
         assert_eq!(c.apply(settings.as_bytes()), Some(true));
         assert_eq!(c.mode, mode);
         assert_eq!(c.host, "example.com");
         assert_eq!(c.delay_ms, 25);
      }
   }

   #[test]
   fn partial_updates_preserve_unrelated_preferences() {
      let mut c = Config::new();
      assert_eq!(c.apply(b"mode=off\r\nhost= example.org \r\nlog=1"), Some(true));
      assert_eq!(c.apply(b"delay=0\nunknown=x\nbroken\xff"), None);
      assert_eq!(c.mode, Mode::Off);
      assert_eq!(c.host, "example.org");
      assert_eq!(c.delay_ms, 0);
   }

   #[test]
   fn logging_requires_explicit_opt_in() {
      let mut c = Config::new();
      assert_eq!(c.apply(b""), None);
      assert_eq!(c.apply(b"log=true"), Some(false));
      assert_eq!(c.apply(b"log=1\nlog=0"), Some(false));
   }

   #[test]
   fn delay_is_bounded() {
      let mut c = Config::new();
      for (input, expected) in [("-1", 0), ("1000", 1000), ("1001", 1000), ("NaN", 50)] {
         c.apply(format!("delay={input}").as_bytes());
         assert_eq!(c.delay_ms, expected);
      }
   }

   #[test]
   fn host_length_is_measured_in_bytes() {
      let mut c = Config::new();
      c.apply(format!("host={}", "a".repeat(255)).as_bytes());
      assert_eq!(c.host.len(), 255);
      c.apply(format!("host={}", "a".repeat(256)).as_bytes());
      assert_eq!(c.host, DEFAULT_HOST);
      c.apply(b"host=  ");
      assert_eq!(c.host, DEFAULT_HOST);
   }
}
