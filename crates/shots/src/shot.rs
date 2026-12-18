use std::io::Cursor;
use std::path::Path;

/// Where a shot comes from, as far as the file tells.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Info {
    /// Physical pixels per logical pixel of the window.
    pub scale: Option<f32>,
    /// The renderer that drew the view, with the backend of a ray traced one.
    pub renderer: Option<String>,
    /// Whether a ray traced view was still refining.
    pub refining: Option<bool>,
    /// The build id of the app.
    pub build: Option<String>,
}

const SCALE: &str = "CADara scale";
const RENDERER: &str = "CADara renderer";
const REFINING: &str = "CADara refining";
const BUILD: &str = "CADara build";

/// A screenshot of the window in physical pixels, 8 bit RGBA row by row.
#[derive(Debug, Clone, PartialEq)]
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub info: Info,
}

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("Could not read the file: {0}.")]
    Io(#[from] std::io::Error),
    #[error(
        "The raw shot holds {found} bytes of pixels, but its header asks for {width} x {height}."
    )]
    Length {
        width: u32,
        height: u32,
        found: usize,
    },
    #[error("The PNG could not be decoded: {0}.")]
    Png(#[from] png::DecodingError),
    #[error("The PNG is {0:?}, not RGB or RGBA.")]
    Color(png::ColorType),
}

#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error("Could not write the file: {0}.")]
    Io(#[from] std::io::Error),
    #[error("The PNG could not be encoded: {0}.")]
    Png(#[from] png::EncodingError),
}

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

impl Shot {
    /// Reads a PNG, or a raw shot of the debug driver (`u32le width, u32le height, RGBA`).
    ///
    /// # Errors
    /// Fails when the file cannot be read or is neither a whole raw shot nor an RGB or RGBA PNG.
    pub fn read(path: &Path) -> Result<Self, ReadError> {
        let bytes = std::fs::read(path)?;
        if bytes.starts_with(PNG_SIGNATURE) {
            Self::from_png(&bytes)
        } else {
            Self::from_raw(&bytes)
        }
    }

    /// The shot in the raw format of the debug driver, which records no [`Info`].
    ///
    /// # Errors
    /// Fails when the bytes hold other than the pixels the header names.
    pub fn from_raw(bytes: &[u8]) -> Result<Self, ReadError> {
        let word = |at: usize| {
            bytes
                .get(at..at + 4)
                .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        let (width, height) = (word(0), word(4));
        let pixels = bytes.get(8..).unwrap_or_default();
        let len = width as usize * height as usize * 4;
        if bytes.len() < 8 || pixels.len() != len {
            return Err(ReadError::Length {
                width,
                height,
                found: pixels.len(),
            });
        }
        Ok(Self {
            width,
            height,
            rgba: pixels.to_vec(),
            info: Info::default(),
        })
    }

    /// The shot in a PNG, with the [`Info`] of its text chunks.
    ///
    /// # Errors
    /// Fails when the PNG cannot be decoded or is not RGB or RGBA.
    pub fn from_png(bytes: &[u8]) -> Result<Self, ReadError> {
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info()?;
        let mut buffer = vec![0; reader.output_buffer_size().unwrap_or_default()];
        let frame = reader.next_frame(&mut buffer)?;
        buffer.truncate(frame.buffer_size());
        let rgba = match frame.color_type {
            png::ColorType::Rgba => buffer,
            png::ColorType::Rgb => buffer
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            other => return Err(ReadError::Color(other)),
        };
        let mut info = Info::default();
        for chunk in &reader.info().uncompressed_latin1_text {
            let text = chunk.text.clone();
            match chunk.keyword.as_str() {
                SCALE => info.scale = text.parse().ok(),
                RENDERER => info.renderer = Some(text),
                REFINING => info.refining = text.parse().ok(),
                BUILD => info.build = Some(text),
                _ => {}
            }
        }
        Ok(Self {
            width: frame.width,
            height: frame.height,
            rgba,
            info,
        })
    }

    /// The shot as a PNG, its [`Info`] in text chunks.
    ///
    /// # Errors
    /// Fails when the pixels do not fill the size or the PNG cannot be encoded.
    pub fn to_png(&self) -> Result<Vec<u8>, WriteError> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let info = &self.info;
        let texts = [
            (SCALE, info.scale.map(|s| s.to_string())),
            (RENDERER, info.renderer.clone()),
            (REFINING, info.refining.map(|r| r.to_string())),
            (BUILD, info.build.clone()),
        ];
        for (keyword, text) in texts {
            if let Some(text) = text {
                encoder.add_text_chunk(keyword.into(), text)?;
            }
        }
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&self.rgba)?;
        writer.finish()?;
        Ok(out)
    }

    /// Writes the shot as a PNG to `path`.
    ///
    /// # Errors
    /// Fails when the PNG cannot be encoded or written.
    pub fn write_png(&self, path: &Path) -> Result<(), WriteError> {
        std::fs::write(path, self.to_png()?)?;
        Ok(())
    }

    /// The size and scale as a report prints them, such as `2800x1800 @2`.
    #[must_use]
    pub fn describe_size(&self) -> String {
        let scale = self
            .info
            .scale
            .map_or_else(|| "?".into(), |s| s.to_string());
        format!("{}x{} @{scale}", self.width, self.height)
    }
}
