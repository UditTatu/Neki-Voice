use std::{
   ffi::c_void,
   sync::{
      Mutex,
      atomic::{
         AtomicBool,
         Ordering,
      },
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
   fn _dyld_image_count() -> u32;
   fn _dyld_get_image_header(index: u32) -> *const c_void;
   fn _dyld_get_image_vmaddr_slide(index: u32) -> isize;
   fn _dyld_register_func_for_add_image(callback: extern "C" fn(*const c_void, isize));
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
   slot: usize,
   old:  usize,
}

static REBOUND: Mutex<Vec<Rebound>> = Mutex::new(Vec::new());
static REGISTERED: AtomicBool = AtomicBool::new(false);

unsafe fn write_slot(slot: usize, value: usize) -> bool {
   let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as usize;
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
            slot: found.slot,
            old,
         });
         changed += 1;
      }
   }
   changed
}

extern "C" fn on_add_image(header: *const c_void, slide: isize) {
   if !ACTIVE.load(Ordering::Relaxed) {
      return;
   }
   let n = unsafe { rebind_image(header as usize, slide, &mut lock(&REBOUND)) };
   if n > 0 {
      say(Level::Debug, &format!("rerouted {n} socket imports in a newly loaded image"));
   }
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
   ACTIVE.store(true, Ordering::Relaxed);

   let (mut total, mut images) = (0, 0);
   {
      let mut rebound = lock(&REBOUND);
      for i in 0..unsafe { _dyld_image_count() } {
         let header = unsafe { _dyld_get_image_header(i) } as usize;
         let n = unsafe { rebind_image(header, _dyld_get_image_vmaddr_slide(i), &mut rebound) };
         total += n;
         images += usize::from(n > 0);
      }
   }
   if !REGISTERED.swap(true, Ordering::Relaxed) {
      unsafe { _dyld_register_func_for_add_image(on_add_image) };
   }
   say(Level::Info, &format!("rerouted {total} socket imports across {images} images"));
   if total == 0 {
      say(Level::Warn, "found no socket imports to reroute, so voice is untouched");
   }
   true
}

pub fn uninstall() {
   ACTIVE.store(false, Ordering::Relaxed);
   let mut rebound = lock(&REBOUND);
   for r in rebound.drain(..).rev() {
      unsafe { write_slot(r.slot, r.old) };
   }
}

