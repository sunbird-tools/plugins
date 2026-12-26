//! Fixes black and blown out highlights when streaming from an HDR display.
//!
//! Desktop Phoenix tone maps HDR captures in its own Direct3D shaders, where no
//! plugin API reaches, so this loads a native library (`native/`) that swaps
//! them for one that clips highlights without losing them. HDR capture itself
//! is behind Discord's `2026-02-go-live-hdr` experiment.

use sunbird::plugin::{
   native,
   ui,
};

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {}

struct HdrStreamFix;

#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [native],
   description: "Fixes black highlights when streaming an HDR screen. Needs Discord's 2026-02-go-live-hdr experiment",
   version: "0.1.0",
   author: "plyrthn",
   platform: ["windows-x86_64"],
   min_sunbird: "2026.12.06.2239",
   warning: "Downloads and runs native code inside Discord to replace its HDR capture shaders",
)]
impl Plugin for HdrStreamFix {
   async fn init() -> Result<(), String> {
      let (Some(url), Some(sha256)) = (
         option_env!("HDR_STREAM_FIX_NATIVE_WINDOWS_X86_64_URL"),
         option_env!("HDR_STREAM_FIX_NATIVE_WINDOWS_X86_64_SHA256"),
      ) else {
         return Err("no native library for this platform in this build".to_owned());
      };
      native::load(url.to_owned(), sha256.to_owned())
         .await
         .inspect_err(|_| {
            ui::toast("HDR Stream Fix couldn't patch this Discord build");
         })?;
      Ok(())
   }
}
