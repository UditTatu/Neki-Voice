// A sleeping task owns its slot until it wakes up. Re-enabling diagnostics
// while it sleeps must not start a second poller.
#[derive(Clone, Copy, Default)]
pub struct Diagnostics {
   debug: bool,
   warnings: bool,
   warned: bool,
   running: bool,
}

impl Diagnostics {
   fn needed(self) -> bool {
      self.debug || (self.warnings && !self.warned)
   }

   pub fn configure(&mut self, debug: bool, warnings: bool) -> bool {
      self.debug = debug;
      self.warnings = warnings;
      if self.running || !self.needed() {
         return false;
      }
      self.running = true;
      true
   }

   pub fn tick(&mut self) -> bool {
      self.running = self.needed();
      self.running
   }

   pub fn take_warning(&mut self) -> bool {
      if !self.warnings || self.warned {
         return false;
      }
      self.warned = true;
      true
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn defaults_never_schedule_a_task() {
      let mut d = Diagnostics::default();
      assert!(!d.configure(false, false));
      assert!(!d.tick());
   }

   #[test]
   fn rapid_toggle_keeps_one_task() {
      let mut d = Diagnostics::default();
      assert!(d.configure(true, false));
      assert!(!d.configure(false, false));
      assert!(!d.configure(false, true));
      assert!(d.tick());
      assert!(d.take_warning());
      assert!(!d.tick());
      assert!(!d.configure(false, true));
   }

   #[test]
   fn debug_continues_after_the_only_warning() {
      let mut d = Diagnostics::default();
      assert!(d.configure(true, true));
      assert!(d.take_warning());
      assert!(!d.take_warning());
      assert!(d.tick());
      assert!(!d.configure(false, false));
      assert!(!d.tick());
      assert!(d.configure(true, false));
   }
}
