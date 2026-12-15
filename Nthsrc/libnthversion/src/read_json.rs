use serde_json::Value;
use tokio::fs;

#[derive(Debug, Clone)]
pub struct PackageJson {
    pub value: Value,
    pub indent: String,
    pub newline: String,
}

#[derive(Debug)]
#[allow(dead_code)]
pub enum ReadJsonError {
    Io(std::io::Error),
    Parse(serde_json::Error),
}
impl From<std::io::Error> for ReadJsonError {
    fn from(e: std::io::Error) -> Self {
        ReadJsonError::Io(e)
    }
}
impl From<serde_json::Error> for ReadJsonError {
    fn from(e: serde_json::Error) -> Self {
        ReadJsonError::Parse(e)
    }
}

pub async fn read_json(path: &str) -> Result<PackageJson, ReadJsonError> {
    let contents = fs::read(path).await?;
    let text = String::from_utf8_lossy(&contents);
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" }.to_string();
    let indent = detect_indent(&text);
    let value: Value = serde_json::from_str(&text)?;
    Ok(PackageJson {
        value,
        indent,
        newline,
    })
}

fn detect_indent(text: &str) -> String {
    for line in text.lines().skip(1) {
        let leading: String = line
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        if !leading.is_empty() {
            return leading;
        }
    }
    "  ".to_string()
}
