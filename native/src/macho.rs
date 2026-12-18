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

// Only form pointers after checking both the file range and mapped range.
fn table(seg: &SegmentCommand64, slide: isize, offset: u32, count: u32, width: usize) -> Option<usize> {
   let start = u64::from(offset).checked_sub(seg.fileoff)?;
   let bytes = (count as usize).checked_mul(width)?;
   if start.checked_add(bytes as u64)? > seg.filesize.min(seg.vmsize) {
      return None;
   }
   let address = (seg.vmaddr as usize).checked_add_signed(slide)?.checked_add(start as usize)?;
   address.checked_add(bytes)?;
   (address != 0).then_some(address)
}

/// # Safety
/// The loader must keep the header, its declared command bytes and all
/// referenced mapped segments readable until this call returns.
pub unsafe fn import_slots(header: usize, slide: isize, wanted: &[&str]) -> Vec<Found> {
   let mut found = Vec::new();
   if header == 0 { return found; }
   let h: MachHeader64 = unsafe { read(header) };
   if h.magic != MH_MAGIC_64 || h.flags & MH_DYLIB_IN_CACHE != 0 {
      return found;
   }

   let Some(first) = header.checked_add(mem::size_of::<MachHeader64>()) else { return found };
   let Some(end) = first.checked_add(h.sizeofcmds as usize) else { return found };
   let mut linkedit = None;
   let mut symtab = None;
   let mut dysymtab = None;
   let mut segments = Vec::new();
   let mut at = first;
   for _ in 0..h.ncmds {
      if end - at < mem::size_of::<LoadCommand>() { return found; }
      let lc: LoadCommand = unsafe { read(at) };
      let len = lc.cmdsize as usize;
      let min = match lc.cmd {
         LC_SEGMENT_64 => mem::size_of::<SegmentCommand64>(),
         LC_SYMTAB => mem::size_of::<SymtabCommand>(),
         LC_DYSYMTAB => mem::size_of::<DysymtabCommand>(),
         _ => mem::size_of::<LoadCommand>(),
      };
      if len < min || len > end - at { return found; }
      match lc.cmd {
         LC_SEGMENT_64 => {
            let seg: SegmentCommand64 = unsafe { read(at) };
            if seg.nsects as usize > (len - min) / mem::size_of::<Section64>() { return found; }
            if name16(&seg.segname) == b"__LINKEDIT" {
               linkedit = Some(seg);
            }
            segments.push(at);
         },
         LC_SYMTAB => symtab = Some(unsafe { read::<SymtabCommand>(at) }),
         LC_DYSYMTAB => dysymtab = Some(unsafe { read::<DysymtabCommand>(at) }),
         _ => {},
      }
      at += len;
   }
   let (Some(linkedit), Some(symtab), Some(dysymtab)) = (linkedit, symtab, dysymtab) else {
      return found;
   };
   if dysymtab.nindirectsyms == 0 {
      return found;
   }

   let Some(syms) = table(&linkedit, slide, symtab.symoff, symtab.nsyms, mem::size_of::<Nlist64>()) else { return found };
   let Some(strs) = table(&linkedit, slide, symtab.stroff, symtab.strsize, 1) else { return found };
   let Some(indirect) = table(&linkedit, slide, dysymtab.indirectsymoff, dysymtab.nindirectsyms, 4) else { return found };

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
         let Some(offset) = sect.addr.checked_sub(seg.vmaddr) else { continue };
         if offset > seg.vmsize || sect.size > seg.vmsize - offset { continue; }
         let Some(slots) = (sect.addr as usize).checked_add_signed(slide) else { continue };
         if slots == 0 || slots % mem::align_of::<usize>() != 0 || slots.checked_add(sect.size as usize).is_none() {
            continue;
         }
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

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn table_must_fit_file_and_memory() {
      let mut seg: SegmentCommand64 = unsafe { mem::zeroed() };
      seg.vmaddr = 4096;
      seg.fileoff = 128;
      seg.filesize = 32;
      seg.vmsize = 16;
      assert_eq!(table(&seg, -8, 136, 2, 4), Some(4096));
      assert_eq!(table(&seg, 0, 127, 1, 1), None);
      assert_eq!(table(&seg, 0, 136, 3, 4), None);
      seg.filesize = 8;
      assert_eq!(table(&seg, 0, 136, 1, 1), None);
      assert_eq!(table(&seg, -5000, 128, 1, 1), None);
      assert_eq!(table(&seg, 0, 128, 2, usize::MAX), None);
   }

   #[test]
   fn truncated_commands_are_ignored() {
      let mut image = [0u32; 10];
      image[0] = MH_MAGIC_64;
      image[4] = 1;
      image[8] = LC_SEGMENT_64;
      for (size, command) in [(0, 0), (4, 8), (8, 0), (8, 8), (8, u32::MAX)] {
         image[5] = size;
         image[9] = command;
         assert!(unsafe { import_slots(image.as_ptr() as usize, 0, &[]) }.is_empty());
      }
   }
}
