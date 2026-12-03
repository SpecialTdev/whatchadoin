use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};

#[derive(Deserialize, Serialize)]
pub(crate) struct Board {
    preamble: String,
    rows: Vec<Row>,
}

#[derive(Deserialize, Serialize)]
struct Row {
    id: String,
    title: String,
    preface: String,
    columns: Vec<Column>,
}

#[derive(Deserialize, Serialize)]
struct Column {
    id: String,
    title: String,
    note: String,
    cards: Vec<Item>,
}

#[derive(Deserialize, Serialize)]
struct Item {
    id: String,
    text: String,
    done: bool,
    children: Vec<Item>,
}

#[derive(Serialize, Deserialize)]
struct WorkspaceFile {
    version: u32,
    board: Board,
}

#[derive(Serialize)]
#[serde(tag = "kind", content = "data", rename_all = "lowercase")]
pub(crate) enum Source {
    Board(Board),
    Legacy(String),
    Missing,
}

pub(crate) fn load(dir: &Path) -> io::Result<Source> {
    match fs::read(dir.join("workspace-kanban.json")) {
        Ok(bytes) => {
            let file: WorkspaceFile = serde_json::from_slice(&bytes)?;
            if file.version != 1 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unsupported workspace version",
                ));
            }
            Ok(Source::Board(file.board))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            match fs::read_to_string(dir.join("workspace-note.md")) {
                Ok(markdown) => Ok(Source::Legacy(markdown)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Source::Missing),
                Err(error) => Err(error),
            }
        }
        Err(error) => Err(error),
    }
}

pub(crate) fn save(dir: &Path, board: Board) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(file.as_file_mut(), &WorkspaceFile { version: 1, board })?;
    file.as_file_mut().flush()?;
    file.as_file().sync_all()?;
    file.persist(dir.join("workspace-kanban.json"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_file_takes_precedence_and_retains_ids_and_nested_objects() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        assert!(matches!(load(path).unwrap(), Source::Missing));
        fs::write(path.join("workspace-note.md"), "").unwrap();
        assert!(matches!(load(path).unwrap(), Source::Legacy(note) if note.is_empty()));

        let board = serde_json::json!({
            "preamble": "intro",
            "rows": [{"id": "r1", "title": "Row", "preface": "",
                "columns": [{"id": "c1", "title": "Column", "note": "context",
                    "cards": [{"id": "i1", "text": "  exact text ", "done": true,
                        "children": [{"id": "i2", "text": "", "done": false, "children": []}]
                    }]
                }]
            }]
        });
        save(path, serde_json::from_value(board.clone()).unwrap()).unwrap();
        let Source::Board(loaded) = load(path).unwrap() else {
            panic!("expected object storage")
        };
        assert_eq!(serde_json::to_value(loaded).unwrap(), board);
        assert_eq!(
            fs::read_to_string(path.join("workspace-note.md")).unwrap(),
            ""
        );

        fs::write(path.join("workspace-kanban.json"), "invalid").unwrap();
        assert!(load(path).is_err());
    }
}
