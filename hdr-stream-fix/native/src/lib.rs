//! Swaps Phoenix's HDR capture pixel shaders for `tonemap.hlsl` as they are
//! created. Its `shadow_lift` variant turns bright neutral pixels black.

#![cfg(all(windows, target_arch = "x86_64"))]

use std::{
   ffi::c_void,
   mem,
   ptr,
   slice,
   sync::{
      OnceLock,
      atomic::{
         AtomicPtr,
         AtomicUsize,
         Ordering,
      },
   },
};

use windows::{
   Win32::Graphics::{
      Direct3D::{
         D3D_DRIVER_TYPE_HARDWARE,
         Fxc::D3DCompile,
      },
      Direct3D11::{
         D3D11_CREATE_DEVICE_BGRA_SUPPORT,
         D3D11_SDK_VERSION,
         D3D11CreateDevice,
         ID3D11Device,
      },
   },
   core::{
      HRESULT,
      Interface,
      s,
   },
};

/// The [`Api`] version this library reads.
const ABI_VERSION: u32 = 1;

/// The prefix of `phoenix_runtime::native::Api` through the last field we use.
#[repr(C)]
pub struct Api {
   pub version: u32,
   pub context: usize,
   pub log:     unsafe extern "C" fn(context: usize, level: u32, text: *const u8, len: usize),
   pub hook: unsafe extern "C" fn(
      context: usize,
      target: *mut c_void,
      detour: *mut c_void,
      original: *mut *mut c_void,
   ) -> i32,
}

type CreatePixelShader = unsafe extern "system" fn(
   device: *mut c_void,
   code: *const u8,
   len: usize,
   linkage: *mut c_void,
   shader: *mut *mut c_void,
) -> HRESULT;

/// The original entry, which Sunbird writes before it writes the jump.
static ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
static LOG: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
static CONTEXT: AtomicUsize = AtomicUsize::new(0);
static TONEMAP: OnceLock<Vec<u8>> = OnceLock::new();

fn log(level: u32, message: &str) {
   let log = LOG.load(Ordering::Acquire);
   if log.is_null() {
      return;
   }
   // SAFETY: init stored Sunbird's log function, which reads the message only
   // for this call.
   unsafe {
      let log: unsafe extern "C" fn(usize, u32, *const u8, usize) = mem::transmute(log);
      log(
         CONTEXT.load(Ordering::Acquire),
         level,
         message.as_ptr(),
         message.len(),
      );
   }
}

/// Whether `code` is one of Phoenix's HDR capture shaders, going by a constant
/// name its reflection data keeps.
fn is_hdr_capture(code: &[u8]) -> bool {
   const NAME: &[u8] = b"needs_st2084\0";
   code.starts_with(b"DXBC") && code.windows(NAME.len()).any(|window| window == NAME)
}

fn compile() -> Result<Vec<u8>, String> {
   let source = include_str!("tonemap.hlsl");
   let (mut blob, mut errors) = (None, None);
   // SAFETY: the source outlives the call and the out pointers are locals.
   unsafe {
      D3DCompile(
         source.as_ptr().cast(),
         source.len(),
         None,
         None,
         None,
         s!("main"),
         s!("ps_4_0"),
         0,
         0,
         &raw mut blob,
         Some(&raw mut errors),
      )
   }
   .map_err(|err| format!("tone map shader didn't compile: {err}"))?;
   let blob = blob.ok_or("tone map shader compiled to nothing")?;
   // SAFETY: the blob owns that many bytes until it drops.
   Ok(
      unsafe { slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize()) }
         .to_vec(),
   )
}

unsafe extern "system" fn create_pixel_shader(
   device: *mut c_void,
   code: *const u8,
   len: usize,
   linkage: *mut c_void,
   shader: *mut *mut c_void,
) -> HRESULT {
   // SAFETY: Sunbird stored the original's entry before the hook could run.
   let original: CreatePixelShader = unsafe { mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
   if !code.is_null()
      && let Some(tonemap) = TONEMAP.get()
      // SAFETY: Phoenix passes `len` readable bytes.
      && is_hdr_capture(unsafe { slice::from_raw_parts(code, len) })
   {
      // SAFETY: Phoenix's arguments with our bytecode in place of its own.
      let result = unsafe { original(device, tonemap.as_ptr(), tonemap.len(), linkage, shader) };
      if result.is_ok() {
         log(2, "replaced an HDR capture shader");
         return result;
      }
      log(1, "Direct3D refused the tone map shader");
   }
   // SAFETY: Phoenix's own arguments.
   unsafe { original(device, code, len, linkage, shader) }
}

fn start(api: &Api) -> Result<(), String> {
   if TONEMAP.get().is_none() {
      let _ = TONEMAP.set(compile()?);
   }
   // a throwaway device, only to read the method's address
   let mut device: Option<ID3D11Device> = None;
   // SAFETY: the out pointer is a local.
   unsafe {
      D3D11CreateDevice(
         None,
         D3D_DRIVER_TYPE_HARDWARE,
         Default::default(),
         D3D11_CREATE_DEVICE_BGRA_SUPPORT,
         None,
         D3D11_SDK_VERSION,
         Some(&raw mut device),
         None,
         None,
      )
   }
   .map_err(|err| format!("no Direct3D device: {err}"))?;
   let device = device.ok_or("no Direct3D device")?;
   let target = device.vtable().CreatePixelShader as *mut c_void;
   // SAFETY: the detour has the method's signature, and Sunbird owns the hook
   // until the plugin unloads.
   let status = unsafe {
      (api.hook)(
         api.context,
         target,
         create_pixel_shader as *mut c_void,
         ORIGINAL.as_ptr(),
      )
   };
   if status != 0 {
      return Err(format!("Sunbird refused the shader hook ({status})"));
   }
   Ok(())
}

/// # Safety
///
/// `api` is null or points to Sunbird's versioned table for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sunbird_native_init(api: *const Api) -> i32 {
   if api.is_null() {
      return -2;
   }
   // SAFETY: every host table begins with the version.
   if unsafe { (*api).version } != ABI_VERSION {
      return -3;
   }
   // SAFETY: a version 1 host supplies this prefix until init returns.
   let api = unsafe { &*api };
   CONTEXT.store(api.context, Ordering::Release);
   LOG.store(api.log as *mut c_void, Ordering::Release);
   match start(api) {
      Ok(()) => {
         log(2, "waiting for the HDR capture shaders");
         0
      },
      Err(err) => {
         log(0, &err);
         -1
      },
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn only_the_hdr_capture_shaders_match() {
      assert!(is_hdr_capture(b"DXBC....needs_st2084\0...."));
      assert!(!is_hdr_capture(b"DXBC....needs_srgb_conversion\0"));
      assert!(!is_hdr_capture(b"needs_st2084\0"));
   }

   #[test]
   fn tone_map_compiles() {
      assert!(compile().unwrap().starts_with(b"DXBC"));
   }
}
