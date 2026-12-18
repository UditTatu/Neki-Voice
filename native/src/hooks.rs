use std::{
   fs,
   mem,
   net::{
      Ipv4Addr,
      Ipv6Addr,
   },
   panic::{
      AssertUnwindSafe,
      catch_unwind,
   },
   sync::{
      Mutex,
      MutexGuard,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicUsize,
         Ordering,
      },
   },
   thread,
   time::{
      Duration,
      Instant,
   },
};

use libc::{
   c_int,
   c_void,
   msghdr,
   size_t,
   sockaddr,
   sockaddr_in,
   sockaddr_in6,
   sockaddr_storage,
   socklen_t,
   ssize_t,
};

use crate::{
   Level,
   home_path,
   quic,
   say,
};

pub type SendtoFn = unsafe extern "C" fn(c_int, *const c_void, size_t, c_int, *const sockaddr, socklen_t) -> ssize_t;
pub type SendmsgFn = unsafe extern "C" fn(c_int, *const msghdr, c_int) -> ssize_t;
pub type SendFn = unsafe extern "C" fn(c_int, *const c_void, size_t, c_int) -> ssize_t;
pub type RecvfromFn = unsafe extern "C" fn(c_int, *mut c_void, size_t, c_int, *mut sockaddr, *mut socklen_t) -> ssize_t;
pub type RecvmsgFn = unsafe extern "C" fn(c_int, *mut msghdr, c_int) -> ssize_t;
pub type RecvFn = unsafe extern "C" fn(c_int, *mut c_void, size_t, c_int) -> ssize_t;

#[derive(Clone, Copy)]
pub struct Real {
   pub sendto:   SendtoFn,
   pub sendmsg:  SendmsgFn,
   pub send:     SendFn,
   pub recvfrom: RecvfromFn,
   pub recvmsg:  RecvmsgFn,
   pub recv:     RecvFn,
}

pub static REAL: OnceLock<Real> = OnceLock::new();
pub static ACTIVE: AtomicBool = AtomicBool::new(false);

const DISCOVERY_LEN: usize = 74;
const MAX_SESSIONS: usize = 32;
const REUSE: Duration = Duration::from_secs(10);
const FORGET: Duration = Duration::from_secs(120);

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

   fn name(self) -> &'static str {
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

pub const DEFAULT_CONFIG: Config = Config {
   mode:     Mode::Both,
   host:     String::new(),
   delay_ms: 50,
};

pub static CONFIG: Mutex<Config> = Mutex::new(DEFAULT_CONFIG);

pub const DEFAULT_HOST: &str = "www.google.com";

struct Session {
   fd:      c_int,
   dest:    sockaddr_storage,
   destlen: socklen_t,
   id:      u64,
   ssrc:    u32,
   started: Instant,
   last:    Instant,
   up:      u64,
   down:    u64,
}

struct Sessions {
   list:    Vec<Session>,
   next_id: u64,
}

static SESSIONS: Mutex<Sessions> = Mutex::new(Sessions {
   list:    Vec::new(),
   next_id: 1,
});
static TRACKED: AtomicUsize = AtomicUsize::new(0);

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
   mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn reset() {
   let mut sessions = lock(&SESSIONS);
   sessions.list = Vec::new();
   TRACKED.store(0, Ordering::Relaxed);
}

pub fn stats() -> Option<(u64, u64, u64, u64)> {
   let sessions = lock(&SESSIONS);
   sessions
      .list
      .iter()
      .max_by_key(|s| s.id)
      .map(|s| (s.id, s.up, s.down, s.started.elapsed().as_millis() as u64))
}

fn real() -> Option<Real> {
   REAL.get().copied()
}

fn is_discovery(packet: &[u8]) -> bool {
   packet.len() == DISCOVERY_LEN && packet[..4] == [0x00, 0x01, 0x00, 70]
}

fn same_dest(a: &sockaddr_storage, alen: socklen_t, b: &sockaddr_storage, blen: socklen_t) -> bool {
   if alen == 0 || alen as usize > mem::size_of::<sockaddr_storage>() || alen != blen || a.ss_family != b.ss_family {
      return false;
   }
   unsafe {
      match c_int::from(a.ss_family) {
         libc::AF_INET => {
            let (x, y) = (&*(a as *const _ as *const sockaddr_in), &*(b as *const _ as *const sockaddr_in));
            x.sin_port == y.sin_port && x.sin_addr.s_addr == y.sin_addr.s_addr
         },
         libc::AF_INET6 => {
            let (x, y) = (&*(a as *const _ as *const sockaddr_in6), &*(b as *const _ as *const sockaddr_in6));
            x.sin6_port == y.sin6_port && x.sin6_addr.s6_addr == y.sin6_addr.s6_addr
         },
         _ => {
            let n = alen as usize;
            std::slice::from_raw_parts(a as *const _ as *const u8, n)
               == std::slice::from_raw_parts(b as *const _ as *const u8, n)
         },
      }
   }
}

fn describe(sa: &sockaddr_storage) -> String {
   unsafe {
      match c_int::from(sa.ss_family) {
         libc::AF_INET => {
            let v = &*(sa as *const _ as *const sockaddr_in);
            format!("{}:{}", Ipv4Addr::from(u32::from_be(v.sin_addr.s_addr)), u16::from_be(v.sin_port))
         },
         libc::AF_INET6 => {
            let v = &*(sa as *const _ as *const sockaddr_in6);
            format!("[{}]:{}", Ipv6Addr::from(v.sin6_addr.s6_addr), u16::from_be(v.sin6_port))
         },
         _ => "?".to_owned(),
      }
   }
}

fn count(fd: c_int, up: bool) {
   if TRACKED.load(Ordering::Relaxed) == 0 {
      return;
   }
   let mut first_reply = None;
   {
      let mut sessions = lock(&SESSIONS);
      // Insertion removes the previous entry for this descriptor.
      if let Some(s) = sessions.list.iter_mut().find(|s| s.fd == fd) {
         if up {
            s.up += 1;
         } else {
            s.down += 1;
            if s.down == 1 {
               first_reply = Some((s.id, s.ssrc));
            }
         }
         s.last = Instant::now();
      }
   }
   if let Some((id, ssrc)) = first_reply {
      say(Level::Info, &format!("first reply on session {id} (ssrc {ssrc})"));
   }
}

fn decoy_packet(host: &str) -> Option<Vec<u8>> {
   if let Ok(custom) = fs::read(home_path("packet.bin"))
      && !custom.is_empty()
   {
      return Some(custom);
   }
   quic::initial(host, &mut |buf| {
      let _ = getrandom::getrandom(buf);
   })
}

unsafe fn send_one(real: &Real, fd: c_int, bytes: &[u8], to: Option<(&sockaddr_storage, socklen_t)>) {
   unsafe {
      match to {
         Some((dest, len)) => {
            (real.sendto)(fd, bytes.as_ptr().cast(), bytes.len(), 0, (dest as *const sockaddr_storage).cast(), len);
         },
         None => {
            (real.send)(fd, bytes.as_ptr().cast(), bytes.len(), 0);
         },
      }
   }
}

unsafe fn before_discovery(real: &Real, fd: c_int, packet: &[u8], to: *const sockaddr, tolen: socklen_t) {
   let mut dest: sockaddr_storage = unsafe { mem::zeroed() };
   let mut destlen = mem::size_of::<sockaddr_storage>() as socklen_t;
   let explicit = !to.is_null() && tolen as usize <= mem::size_of::<sockaddr_storage>();
   unsafe {
      if explicit {
         std::ptr::copy_nonoverlapping(to.cast::<u8>(), (&mut dest as *mut sockaddr_storage).cast(), tolen as usize);
         destlen = tolen;
      } else if libc::getpeername(fd, (&mut dest as *mut sockaddr_storage).cast(), &mut destlen) != 0 {
         destlen = 0;
      }
   }
   let ssrc = u32::from_be_bytes([packet[4], packet[5], packet[6], packet[7]]);
   let now = Instant::now();

   let id = {
      let mut sessions = lock(&SESSIONS);
      if let Some(s) = sessions.list.iter_mut().filter(|s| s.fd == fd).max_by_key(|s| s.id)
         && same_dest(&dest, destlen, &s.dest, s.destlen)
         && now.duration_since(s.last) < REUSE
      {
         s.last = now;
         return;
      }
      sessions.list.retain(|s| s.fd != fd && now.duration_since(s.last) <= FORGET);
      if sessions.list.len() >= MAX_SESSIONS
         && let Some(oldest) = sessions.list.iter().enumerate().min_by_key(|(_, s)| s.last).map(|(i, _)| i)
      {
         sessions.list.swap_remove(oldest);
      }
      let id = sessions.next_id;
      sessions.next_id += 1;
      sessions.list.push(Session {
         fd,
         dest,
         destlen,
         id,
         ssrc,
         started: now,
         last: now,
         up: 0,
         down: 0,
      });
      TRACKED.store(sessions.list.len(), Ordering::Relaxed);
      id
   };

   let (mode, host, delay_ms) = {
      let config = lock(&CONFIG);
      let host = if config.host.is_empty() { DEFAULT_HOST.to_owned() } else { config.host.clone() };
      (config.mode, host, config.delay_ms)
   };
   let where_ = describe(&dest);
   if mode == Mode::Off {
      say(Level::Info, &format!("voice session {id} (ssrc {ssrc}) to {where_}, decoys off"));
      return;
   }

   let target = explicit.then_some((&dest, destlen));
   if matches!(mode, Mode::Both | Mode::Packet) {
      match decoy_packet(&host) {
         Some(decoy) => unsafe { send_one(real, fd, &decoy, target) },
         None => say(Level::Warn, &format!("couldn't build the decoy packet for host {host}")),
      }
   }
   if matches!(mode, Mode::Both | Mode::Bytes) {
      unsafe {
         send_one(real, fd, &[0x00], target);
         send_one(real, fd, &[0x01], target);
      }
   }
   say(
      Level::Info,
      &format!("voice session {id} (ssrc {ssrc}) to {where_}: decoys {}, then {delay_ms}ms", mode.name()),
   );
   if delay_ms > 0 {
      thread::sleep(Duration::from_millis(delay_ms));
   }
}

fn guarded(f: impl FnOnce()) {
   let _ = catch_unwind(AssertUnwindSafe(f));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn neki_sendto(
   fd: c_int,
   buf: *const c_void,
   len: size_t,
   flags: c_int,
   to: *const sockaddr,
   tolen: socklen_t,
) -> ssize_t {
   let Some(real) = real() else {
      return unsafe { libc::sendto(fd, buf, len, flags, to, tolen) };
   };
   if ACTIVE.load(Ordering::Relaxed) && !buf.is_null() && len == DISCOVERY_LEN {
      let packet = unsafe { std::slice::from_raw_parts(buf.cast::<u8>(), len) };
      if is_discovery(packet) {
         guarded(|| unsafe { before_discovery(&real, fd, packet, to, tolen) });
      }
   }
   let r = unsafe { (real.sendto)(fd, buf, len, flags, to, tolen) };
   if r > 0 {
      guarded(|| count(fd, true));
   }
   r
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn neki_send(fd: c_int, buf: *const c_void, len: size_t, flags: c_int) -> ssize_t {
   let Some(real) = real() else {
      return unsafe { libc::send(fd, buf, len, flags) };
   };
   if ACTIVE.load(Ordering::Relaxed) && !buf.is_null() && len == DISCOVERY_LEN {
      let packet = unsafe { std::slice::from_raw_parts(buf.cast::<u8>(), len) };
      if is_discovery(packet) {
         guarded(|| unsafe { before_discovery(&real, fd, packet, std::ptr::null(), 0) });
      }
   }
   let r = unsafe { (real.send)(fd, buf, len, flags) };
   if r > 0 {
      guarded(|| count(fd, true));
   }
   r
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn neki_sendmsg(fd: c_int, msg: *const msghdr, flags: c_int) -> ssize_t {
   let Some(real) = real() else {
      return unsafe { libc::sendmsg(fd, msg, flags) };
   };
   if ACTIVE.load(Ordering::Relaxed) && !msg.is_null() && msg.is_aligned() {
      guarded(|| unsafe {
         let m = &*msg;
         if m.msg_iov.is_null() || !(1..=1024).contains(&m.msg_iovlen)
            || !m.msg_iov.is_aligned() {
            return;
         }
         let iovs = std::slice::from_raw_parts(m.msg_iov, m.msg_iovlen as usize);
         if iovs.iter().try_fold(0usize, |n, v| n.checked_add(v.iov_len)) != Some(DISCOVERY_LEN) {
            return;
         }
         let mut flat = [0u8; DISCOVERY_LEN];
         let mut offset = 0;
         for v in iovs {
            // C allows empty entries without storage. Rust slices require
            // a valid non-null pointer even when their length is zero.
            if v.iov_len == 0 {
               continue;
            }
            if v.iov_base.is_null() {
               return;
            }
            let end = offset + v.iov_len;
            flat[offset..end].copy_from_slice(std::slice::from_raw_parts(v.iov_base.cast::<u8>(), v.iov_len));
            offset = end;
         }
         if is_discovery(&flat) {
            let (to, tolen) = if m.msg_name.is_null() {
               (std::ptr::null(), 0)
            } else {
               (m.msg_name.cast::<sockaddr>().cast_const(), m.msg_namelen)
            };
            before_discovery(&real, fd, &flat, to, tolen);
         }
      });
   }
   let r = unsafe { (real.sendmsg)(fd, msg, flags) };
   if r > 0 {
      guarded(|| count(fd, true));
   }
   r
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn neki_recvfrom(
   fd: c_int,
   buf: *mut c_void,
   len: size_t,
   flags: c_int,
   from: *mut sockaddr,
   fromlen: *mut socklen_t,
) -> ssize_t {
   let r = match real() {
      Some(real) => unsafe { (real.recvfrom)(fd, buf, len, flags, from, fromlen) },
      None => unsafe { libc::recvfrom(fd, buf, len, flags, from, fromlen) },
   };
   if r > 0 {
      guarded(|| count(fd, false));
   }
   r
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn neki_recvmsg(fd: c_int, msg: *mut msghdr, flags: c_int) -> ssize_t {
   let r = match real() {
      Some(real) => unsafe { (real.recvmsg)(fd, msg, flags) },
      None => unsafe { libc::recvmsg(fd, msg, flags) },
   };
   if r > 0 {
      guarded(|| count(fd, false));
   }
   r
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn neki_recv(fd: c_int, buf: *mut c_void, len: size_t, flags: c_int) -> ssize_t {
   let r = match real() {
      Some(real) => unsafe { (real.recv)(fd, buf, len, flags) },
      None => unsafe { libc::recv(fd, buf, len, flags) },
   };
   if r > 0 {
      guarded(|| count(fd, false));
   }
   r
}
