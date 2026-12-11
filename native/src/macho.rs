use std::{
   mem,
   ptr,
};

pub const MH_MAGIC_64: u32 = 0xfeed_facf;
pub const MH_DYLIB_IN_CACHE: u32 = 0x8000_0000;
const LC_SEGMENT_64: u32 = 0x19;
const LC_SYMTAB: u32 = 0x2;
const LC_DYSYMTAB: u32 = 0xb;
const SECTION_TYPE: u32 = 0xff;
const S_NON_LAZY_SYMBOL_POINTERS: u32 = 0x6;
const S_LAZY_SYMBOL_POINTERS: u32 = 0x7;
const INDIRECT_SYMBOL_LOCAL: u32 = 0x8000_0000;
const INDIRECT_SYMBOL_ABS: u32 = 0x4000_0000;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MachHeader64 {
   pub magic:      u32,
   pub cputype:    i32,
   pub cpusubtype: i32,
   pub filetype:   u32,
   pub ncmds:      u32,
   pub sizeofcmds: u32,
   pub flags:      u32,
   pub reserved:   u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct LoadCommand {
   cmd:     u32,
   cmdsize: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SegmentCommand64 {
   pub cmd:      u32,
   pub cmdsize:  u32,
   pub segname:  [u8; 16],
   pub vmaddr:   u64,
   pub vmsize:   u64,
   pub fileoff:  u64,
   pub filesize: u64,
   pub maxprot:  i32,
   pub initprot: i32,
   pub nsects:   u32,
   pub flags:    u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Section64 {
   sectname:  [u8; 16],
   segname:   [u8; 16],
   addr:      u64,
   size:      u64,
   offset:    u32,
   align:     u32,
   reloff:    u32,
   nreloc:    u32,
   flags:     u32,
   reserved1: u32,
   reserved2: u32,
   reserved3: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SymtabCommand {
   cmd:     u32,
   cmdsize: u32,
   symoff:  u32,
   nsyms:   u32,
   stroff:  u32,
   strsize: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DysymtabCommand {
   cmd:            u32,
   cmdsize:        u32,
   ilocalsym:      u32,
   nlocalsym:      u32,
   iextdefsym:     u32,
   nextdefsym:     u32,
   iundefsym:      u32,
   nundefsym:      u32,
   tocoff:         u32,
   ntoc:           u32,
   modtaboff:      u32,
   nmodtab:        u32,
   extrefsymoff:   u32,
   nextrefsyms:    u32,
   indirectsymoff: u32,
   nindirectsyms:  u32,
   extreloff:      u32,
   nextrel:        u32,
   locreloff:      u32,
   nlocrel:        u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Nlist64 {
   n_strx:  u32,
   n_type:  u8,
   n_sect:  u8,
   n_desc:  u16,
   n_value: u64,
}

unsafe fn read<T: Copy>(at: usize) -> T {
   unsafe { ptr::read_unaligned(at as *const T) }
}

fn name16(name: &[u8; 16]) -> &[u8] {
   let end = name.iter().position(|&b| b == 0).unwrap_or(16);
   &name[..end]
}

unsafe fn c_str<'a>(at: usize, limit: usize) -> &'a [u8] {
   let bytes = unsafe { std::slice::from_raw_parts(at as *const u8, limit) };
   let end = bytes.iter().position(|&b| b == 0).unwrap_or(limit);
   &bytes[..end]
}

pub struct Found {
   pub slot:    usize,
   pub binding: usize,
}

pub unsafe fn import_slots(header: usize, slide: isize, wanted: &[&str]) -> Vec<Found> {
   let mut found = Vec::new();
   let h: MachHeader64 = unsafe { read(header) };
   if h.magic != MH_MAGIC_64 || h.flags & MH_DYLIB_IN_CACHE != 0 {
      return found;
   }

   let first = header + mem::size_of::<MachHeader64>();
   let mut linkedit = None;
   let mut symtab = None;
   let mut dysymtab = None;
   let mut segments = Vec::new();
   let mut at = first;
   for _ in 0..h.ncmds {
      let lc: LoadCommand = unsafe { read(at) };
      match lc.cmd {
         LC_SEGMENT_64 => {
            let seg: SegmentCommand64 = unsafe { read(at) };
            if name16(&seg.segname) == b"__LINKEDIT" {
               linkedit = Some(seg);
            }
            segments.push(at);
         },
         LC_SYMTAB => symtab = Some(unsafe { read::<SymtabCommand>(at) }),
         LC_DYSYMTAB => dysymtab = Some(unsafe { read::<DysymtabCommand>(at) }),
         _ => {},
      }
      if lc.cmdsize == 0 {
         break;
      }
      at += lc.cmdsize as usize;
   }
   let (Some(linkedit), Some(symtab), Some(dysymtab)) = (linkedit, symtab, dysymtab) else {
      return found;
   };
   if dysymtab.nindirectsyms == 0 {
      return found;
   }

   let base = (slide as usize).wrapping_add(linkedit.vmaddr as usize).wrapping_sub(linkedit.fileoff as usize);
   let syms = base + symtab.symoff as usize;
   let strs = base + symtab.stroff as usize;
   let indirect = base + dysymtab.indirectsymoff as usize;

   for seg_at in segments {
      let seg: SegmentCommand64 = unsafe { read(seg_at) };
      let segname = name16(&seg.segname);
      if segname != b"__DATA" && segname != b"__DATA_CONST" {
         continue;
      }
      let mut sect_at = seg_at + mem::size_of::<SegmentCommand64>();
      for _ in 0..seg.nsects {
         let sect: Section64 = unsafe { read(sect_at) };
         sect_at += mem::size_of::<Section64>();
         let kind = sect.flags & SECTION_TYPE;
         if kind != S_LAZY_SYMBOL_POINTERS && kind != S_NON_LAZY_SYMBOL_POINTERS {
            continue;
         }
         let slots = (slide as usize).wrapping_add(sect.addr as usize);
         for k in 0..(sect.size as usize / mem::size_of::<usize>()) {
            let index = sect.reserved1 as usize + k;
            if index >= dysymtab.nindirectsyms as usize {
               break;
            }
            let sym: u32 = unsafe { read(indirect + index * 4) };
            if sym & (INDIRECT_SYMBOL_ABS | INDIRECT_SYMBOL_LOCAL) != 0 || sym >= symtab.nsyms {
               continue;
            }
            let entry: Nlist64 = unsafe { read(syms + sym as usize * mem::size_of::<Nlist64>()) };
            if entry.n_strx >= symtab.strsize {
               continue;
            }
            let name = unsafe { c_str(strs + entry.n_strx as usize, (symtab.strsize - entry.n_strx) as usize) };
            let Some(name) = name.strip_prefix(b"_") else {
               continue;
            };
            if let Some(binding) = wanted.iter().position(|w| w.as_bytes() == name) {
               found.push(Found {
                  slot: slots + k * mem::size_of::<usize>(),
                  binding,
               });
            }
         }
      }
   }
   found
}

