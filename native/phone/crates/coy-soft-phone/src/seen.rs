//! A file beside a conversation. The lab can compare the bytes on stdout with the original.

use std::io::Write;

use coy_phone_core::{Connection, PhoneError, SeenFailure};

pub enum What {
    File,
    Text,
    Picture(u32, u32),
    Page(u32, u32, Option<String>),
}

fn refused(why: SeenFailure) -> PhoneError {
    PhoneError::Refused { code: None, message: format!("{why:?}") }
}

fn write(bytes: &[u8]) -> Result<(), PhoneError> {
    std::io::stdout().write_all(bytes).map_err(|error| PhoneError::Protocol(error.to_string()))
}

impl What {
    pub fn parse(args: &[&str]) -> Option<Self> {
        Some(match args {
            [] => Self::File,
            ["text"] => Self::Text,
            ["picture", width, height] => Self::Picture(width.parse().ok()?, height.parse().ok()?),
            ["page", page, width, password @ ..] if password.len() < 2 => {
                Self::Page(page.parse().ok()?, width.parse().ok()?, password.first().map(ToString::to_string))
            }
            _ => return None,
        })
    }

    pub async fn show(self, phone: &Connection, session: &str, path: &str) -> Result<(), PhoneError> {
        let file = phone.find_file(session, path).await.map_err(refused)?;
        match self {
            Self::File => println!("{:?}\t{}\t{}", file.kind, file.size, file.path),
            Self::Text => {
                let mut from = 0;
                loop {
                    let text = phone.file_text(&file, from).await.map_err(refused)?;
                    if text.is_binary {
                        return Err(PhoneError::Protocol("not text".into()));
                    }
                    write(text.text.as_bytes())?;
                    let Some(next) = text.next else { break };
                    from = next;
                }
            }
            Self::Picture(width, height) => {
                let picture = phone.file_picture(&file, width, height).await.map_err(refused)?;
                eprintln!("{}x{}", picture.width, picture.height);
                write(&picture.bytes)?;
            }
            Self::Page(page, width, password) => {
                let shown = phone.file_page(&file, page, width, password.as_deref()).await.map_err(refused)?;
                eprintln!("{} of {}, {}x{}, {}", page + 1, shown.count, shown.width, shown.height, shown.revision);
                write(&shown.bytes)?;
            }
        }
        Ok(())
    }
}
