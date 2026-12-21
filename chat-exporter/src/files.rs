//! Saving through Sunbird. Only Sunbird knows where the files are, and nothing
//! written can be read, replaced or deleted from here.

use std::{
   collections::HashMap,
   rc::Rc,
};

use crate::{
   discord::Fail,
   sunbird::plugin::files::{
      self,
      FileError,
      Folder,
   },
};

/// The most bytes handed over at once.
const CHUNK: usize = 1 << 20;
/// The longest file name, in bytes. Sunbird refuses names over 240.
const LONGEST: usize = 120;

/// What an export left on disk.
#[derive(Clone, Debug)]
pub struct Saved {
   pub name:   String,
   /// Missing for a single file, which the user put somewhere themselves.
   pub folder: Option<Rc<Folder>>,
}

/// A transcript being written. Dropping it closes the file.
pub struct File {
   page:   files::File,
   folder: Option<Rc<Folder>>,
   /// How often each name was used beside the page.
   taken:  HashMap<String, u32>,
}

impl File {
   /// Makes a page in a new folder that has room for its files.
   pub fn in_folder(stem: &str, extension: &str) -> Result<Self, Fail> {
      let folder = files::new_folder().map_err(Fail::Save)?;
      // The underscore puts the page above its hundreds of pictures.
      let page = folder
         .create(&fit(&format!("_{stem}.{extension}")))
         .map_err(Fail::Save)?;
      Ok(Self {
         page,
         folder: Some(Rc::new(folder)),
         taken: HashMap::new(),
      })
   }

   /// Asks the user where a single file goes.
   pub async fn ask(stem: &str, extension: &str) -> Result<Self, Fail> {
      let page = files::save_as(fit(&format!("{stem}.{extension}")))
         .await
         .map_err(Fail::Save)?;
      Ok(Self {
         page:   page.ok_or(Fail::NoPlace)?,
         folder: None,
         taken:  HashMap::new(),
      })
   }

   pub fn saved(&self) -> Saved {
      Saved {
         name:   self.page.name(),
         folder: self.folder.clone(),
      }
   }

   pub async fn write(&self, text: &str) -> Result<(), Fail> {
      write(&self.page, text.as_bytes()).await
   }

   /// Saves a file beside the page and answers the name it got.
   pub async fn attach(&mut self, name: &str, bytes: &[u8]) -> Result<String, Fail> {
      let folder = self.folder.as_ref().ok_or(Fail::Save(FileError::Disk))?;
      let name = fit(name);
      let (stem, extension) = name
         .rsplit_once('.')
         .map_or((name.as_str(), ""), |(a, b)| (a, b));
      // Windows and macOS take `A.png` and `a.png` for the same file.
      let count = self.taken.entry(name.to_lowercase()).or_insert(0);
      loop {
         *count += 1;
         let tried = match (*count, extension) {
            (1, _) => name.clone(),
            (copy, "") => format!("{stem}-{copy}"),
            (copy, _) => format!("{stem}-{copy}.{extension}"),
         };
         match folder.create(&tried) {
            Ok(file) => {
               write(&file, bytes).await?;
               return Ok(file.name());
            },
            Err(FileError::AlreadyExists) if *count < 10_000 => {},
            Err(err) => return Err(Fail::Save(err)),
         }
      }
   }
}

async fn write(file: &files::File, bytes: &[u8]) -> Result<(), Fail> {
   for chunk in bytes.chunks(CHUNK) {
      file.write(chunk.to_vec()).await.map_err(Fail::Save)?;
   }
   Ok(())
}

/// Shortens a name to what every system takes, and keeps its extension.
fn fit(name: &str) -> String {
   let name = name.trim_matches([' ', '.']);
   if name.is_empty() {
      return "file".to_owned();
   }
   if name.len() <= LONGEST {
      return name.to_owned();
   }
   let extension = name
      .rsplit_once('.')
      .map(|(_, end)| end)
      .filter(|end| end.len() <= 10);
   let end = extension.map_or_else(String::new, |end| format!(".{end}"));
   let stem = &name[..name.floor_char_boundary(LONGEST - end.len())];
   format!("{}{end}", stem.trim_end_matches([' ', '.']))
}
