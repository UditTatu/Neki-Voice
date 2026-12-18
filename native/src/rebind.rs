use std::{
   collections::BTreeMap,
   ffi::c_void,
   sync::{
      Mutex,
      Once,
      atomic::Ordering,
   },
};

use crate::{
   Level,
   hooks::{
      self,
      ACTIVE,
      REAL,
      Real,
      lock,
   },
   macho,
   say,
};

unsafe extern "C" {
   fn _dyld_register_func_for_add_image(callback: extern "C" fn(*const c_void, isize));
   fn _dyld_register_func_for_remove_image(callback: extern "C" fn(*const c_void, isize));
   fn vm_protect(task: u32, address: usize, size: usize, set_maximum: i32, protection: i32) -> i32;
   static mach_task_self_: u32;
}

const VM_PROT_READ: i32 = 1;
const VM_PROT_WRITE: i32 = 2;
const VM_PROT_COPY: i32 = 0x10;

const NAMES: [&str; 12] = [
   "sendto",
   "sendto$NOCANCEL",
   "sendmsg",
   "sendmsg$NOCANCEL",
   "send",
   "send$NOCANCEL",
   "recvfrom",
   "recvfrom$NOCANCEL",
   "recvmsg",
   "recvmsg$NOCANCEL",
   "recv",
   "recv$NOCANCEL",
];

fn detours() -> [usize; 12] {
   let sendto = hooks::neki_sendto as *const () as usize;
   let sendmsg = hooks::neki_sendmsg as *const () as usize;
   let send = hooks::neki_send as *const () as usize;
   let recvfrom = hooks::neki_recvfrom as *const () as usize;
   let recvmsg = hooks::neki_recvmsg as *const () as usize;
   let recv = hooks::neki_recv as *const () as usize;
   [sendto, sendto, sendmsg, sendmsg, send, send, recvfrom, recvfrom, recvmsg, recvmsg, recv, recv]
}

struct Rebound {
   image: usize,
   installed: usize,
   slot: usize,
   old:  usize,
}

static REBOUND: Mutex<Vec<Rebound>> = Mutex::new(Vec::new());
static REGISTERED: Once = Once::new();
// Lock order is IMAGES then REBOUND. Never call the loader while holding either lock.
static IMAGES: Mutex<BTreeMap<usize, isize>> = Mutex::new(BTreeMap::new());

unsafe fn write_slot(slot: usize, value: usize) -> bool {
   let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as usize;
   if !page.is_power_of_two() { return false; }
   let start = slot & !(page - 1);
   let protection = VM_PROT_READ | VM_PROT_WRITE | VM_PROT_COPY;
   if unsafe { vm_protect(mach_task_self_, start, page, 0, protection) } != 0 {
      return false;
   }
   unsafe { (slot as *mut usize).write_volatile(value) };
   true
}

unsafe fn rebind_image(header: usize, slide: isize, rebound: &mut Vec<Rebound>) -> usize {
   if header == 0 {
      return 0;
   }
   let detours = detours();
   let mut changed = 0;
   for found in unsafe { macho::import_slots(header, slide, &NAMES) } {
      let detour = detours[found.binding];
      let old = unsafe { (found.slot as *const usize).read_volatile() };
      if old == detour {
         continue;
      }
      if unsafe { write_slot(found.slot, detour) } {
         rebound.push(Rebound {
            image: header,
            installed: detour,
            slot: found.slot,
            old,
         });
         changed += 1;
      }
   }
   changed
}

extern "C" fn on_add_image(header: *const c_void, slide: isize) {
   let mut images = lock(&IMAGES);
   images.insert(header as usize, slide);
   let mut entries = lock(&REBOUND);
   if ACTIVE.load(Ordering::Acquire) {
      unsafe { rebind_image(header as usize, slide, &mut entries) };
   }
}

// The slot addresses cease to be valid when their owning image goes away.
extern "C" fn on_remove_image(header: *const c_void, _slide: isize) {
   let mut images = lock(&IMAGES);
   images.remove(&(header as usize));
   forget_image(&mut lock(&REBOUND), header as usize);
}

fn forget_image(entries: &mut Vec<Rebound>, image: usize) {
   entries.retain(|entry| entry.image != image);
}

unsafe fn symbol<T: Copy>(name: &str) -> Option<T> {
   let c = std::ffi::CString::new(name).ok()?;
   let found = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c.as_ptr()) };
   (!found.is_null()).then(|| unsafe { std::mem::transmute_copy::<*mut c_void, T>(&found) })
}

pub fn install() -> bool {
   let real = unsafe {
      (|| {
         Some(Real {
            sendto:   symbol("sendto")?,
            sendmsg:  symbol("sendmsg")?,
            send:     symbol("send")?,
            recvfrom: symbol("recvfrom")?,
            recvmsg:  symbol("recvmsg")?,
            recv:     symbol("recv")?,
         })
      })()
   };
   let Some(real) = real else {
      say(Level::Error, "couldn't find the system socket calls");
      return false;
   };
   let _ = REAL.set(real);
   // Registration also reports already loaded images. Do not walk a changing
   // list by index or reuse pointers after a removal callback.
   REGISTERED.call_once(|| unsafe {
      _dyld_register_func_for_remove_image(on_remove_image);
      _dyld_register_func_for_add_image(on_add_image);
   });

   let (mut total, mut images) = (0, 0);
   {
      let live = lock(&IMAGES);
      let mut rebound = lock(&REBOUND);
      ACTIVE.store(true, Ordering::Release);
      for (&header, &slide) in live.iter() {
         let n = unsafe { rebind_image(header, slide, &mut rebound) };
         total += n;
         images += usize::from(n > 0);
      }
   }
   say(Level::Info, &format!("rerouted {total} socket imports across {images} images"));
   if total == 0 {
      say(Level::Warn, "found no socket imports to reroute, so voice is untouched");
   }
   true
}

pub fn uninstall() {
   let mut rebound = lock(&REBOUND);
   ACTIVE.store(false, Ordering::Release);
   for r in rebound.drain(..).rev() {
      // A different component may have replaced this entry since installation.
      if unsafe { (r.slot as *const usize).read_volatile() } == r.installed {
         unsafe { write_slot(r.slot, r.old) };
      }
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn removal_discards_only_the_departing_images_slots() {
      // Synthetic identifiers only. This test must never touch process memory.
      let mut entries = vec![
         Rebound { image: 1, slot: 8, old: 0, installed: 0 },
         Rebound { image: 2, slot: 16, old: 0, installed: 0 },
         Rebound { image: 1, slot: 24, old: 0, installed: 0 },
      ];
      forget_image(&mut entries, 1);
      forget_image(&mut entries, 1);
      assert_eq!(entries.len(), 1);
      assert_eq!(entries[0].slot, 16);
   }
}
