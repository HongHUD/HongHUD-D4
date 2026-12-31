//! Poll immutable desktop commands without repeatedly deserializing the guide.
use super::Selection;
use crate::session::{InstanceId, SELECTION_FILE};
use std::{
    fs::File,
    hash::{DefaultHasher, Hasher},
    io::{self, Read},
    os::windows::io::AsRawHandle,
    path::Path,
};
use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION},
};

#[derive(Default)]
pub(super) struct Reader {
    file: Option<SelectionFile>,
    // Only profiles without a stable file ID need to retain command bytes.
    fallback_bytes: Option<Vec<u8>>,
    last: Option<CommandStamp>,
}

impl Reader {
    pub(super) fn invalidate(&mut self) {
        // Force a re-read after a transient failure. Never forget the last
        // accepted revision or a restored file could roll back the session.
        self.file = None;
        self.fallback_bytes = None;
    }

    pub(super) fn read(
        &mut self,
        dir: &Path,
        instance: Option<InstanceId>,
    ) -> io::Result<Option<Selection>> {
        let file = File::open(dir.join(SELECTION_FILE))?;
        let stamp = SelectionFile::inspect(&file);
        self.read_file(file, stamp, instance)
    }

    fn read_file(
        &mut self,
        mut file: impl Read,
        stamp: SelectionFile,
        instance: Option<InstanceId>,
    ) -> io::Result<Option<Selection>> {
        let reliable = stamp.index != 0 && stamp.volume != 0;
        if reliable && self.file.as_ref() == Some(&stamp) {
            return Ok(None);
        }
        let mut bytes = Vec::with_capacity(stamp.size.min(4_000_000) as usize);
        file.read_to_end(&mut bytes)?;
        drop(file);
        // A redirected profile can report zero or no ID for every file.
        // Equal length and timestamp alone cannot prove a command is unchanged.
        if !reliable && self.fallback_bytes.as_ref() == Some(&bytes) {
            return Ok(None);
        }
        let selection: Selection = serde_json::from_slice(&bytes)?;
        if let Some(id) = instance {
            // Only the launch argument may identify the owner. A standalone
            // replay might contain an ID but has no live desktop job.
            if selection.session_id != Some(id) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let command = CommandStamp::from_selection(&selection, &bytes)?;
            if self.last.as_ref().is_some_and(|old| !command.follows(old)) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            self.last = Some(command);
        }
        self.file = reliable.then_some(stamp);
        self.fallback_bytes = (!reliable).then_some(bytes);
        Ok(Some(selection))
    }
}

struct CommandStamp {
    revision: u64,
    variant_revision: u64,
    fingerprint: u64,
}

impl CommandStamp {
    fn from_selection(selection: &Selection, bytes: &[u8]) -> io::Result<Self> {
        let variant_revision = selection
            .variant_revision
            .filter(|v| (1..=selection.revision).contains(v))
            .ok_or(io::ErrorKind::InvalidData)?;
        // A recovery may repeat the same bytes. A revision is immutable even
        // when its guide and variant happen to match another command.
        let mut hasher = DefaultHasher::new();
        hasher.write(bytes);
        Ok(Self {
            revision: selection.revision,
            variant_revision,
            fingerprint: hasher.finish(),
        })
    }

    fn follows(&self, previous: &Self) -> bool {
        if self.revision == previous.revision {
            return self.fingerprint == previous.fingerprint;
        }
        self.revision > previous.revision
            && (self.variant_revision == previous.variant_revision
                || self.variant_revision > previous.revision)
    }
}

/// An atomic replacement can have the same length and modification time as
/// its predecessor. Inspect and read the same open file to avoid racing rename.
#[derive(Default, PartialEq, Eq)]
struct SelectionFile {
    volume: u32,
    index: u64,
    modified: u64,
    size: u64,
}

impl SelectionFile {
    fn inspect(file: &File) -> Self {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: file retains ownership of the borrowed handle during the call.
        let handle = HANDLE(file.as_raw_handle());
        if unsafe { GetFileInformationByHandle(handle, &mut info) }.is_err() {
            return Self::default();
        }
        let pair = |high: u32, low: u32| (u64::from(high) << 32) | u64::from(low);
        Self {
            volume: info.dwVolumeSerialNumber,
            index: pair(info.nFileIndexHigh, info.nFileIndexLow),
            modified: pair(
                info.ftLastWriteTime.dwHighDateTime,
                info.ftLastWriteTime.dwLowDateTime,
            ),
            size: pair(info.nFileSizeHigh, info.nFileSizeLow),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_ids_compare_bytes_and_recover_after_a_fault() {
        let id = Some(InstanceId(1));
        let command = |revision| {
            serde_json::to_vec(&serde_json::json!({
            "session_id":id, "revision":revision, "variant_revision":1, "build_key":"a", "variant":0,
            "build":{"bd":"Test","title":"test","variants":[{"name":"a","totalPoints":0,"nodes":[]}]}
        })).unwrap()
        };
        let (first, second) = (command(1), command(2));
        assert_eq!(first.len(), second.len());
        for (volume, index) in [(0, 0), (1, 0), (0, 1)] {
            let mut reader = Reader::default();
            let stamp = || SelectionFile {
                volume,
                index,
                modified: 7,
                size: first.len() as u64,
            };
            let read = |reader: &mut Reader, bytes: &[u8]| reader.read_file(bytes, stamp(), id);
            assert_eq!(read(&mut reader, &first).unwrap().unwrap().revision, 1);
            assert!(read(&mut reader, &first).unwrap().is_none());
            assert_eq!(read(&mut reader, &second).unwrap().unwrap().revision, 2);
            assert!(read(&mut reader, &second).unwrap().is_none());
            assert!(read(&mut reader, b"{").is_err());
            reader.invalidate();
            assert!(read(&mut reader, &first).is_err());
            assert_eq!(read(&mut reader, &second).unwrap().unwrap().revision, 2);
            // A regular local file discards the fallback copy.
            let regular = SelectionFile {
                volume: 1,
                index: 1,
                ..stamp()
            };
            assert!(reader
                .read_file(second.as_slice(), regular, id)
                .unwrap()
                .is_some());
            assert!(reader.fallback_bytes.is_none());
        }
    }
}
