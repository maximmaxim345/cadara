#![allow(dead_code)]

use occara::step::Srgb;

/// A STEP file as text that gets styles.
#[derive(Clone)]
pub struct Styled {
    pub text: String,
    next: usize,
}

impl Styled {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self {
            text: String::from_utf8(bytes).unwrap(),
            next: 90_000,
        }
    }

    /// Adds `entity` and returns its reference.
    pub fn add(&mut self, entity: &str) -> String {
        self.next += 1;
        let at = self.text.rfind("ENDSEC;").unwrap();
        self.text
            .insert_str(at, &format!("#{} = {entity};\n", self.next));
        format!("#{}", self.next)
    }

    /// The references of all entities of `kind`, in file order.
    pub fn all(&self, kind: &str) -> Vec<String> {
        self.text
            .lines()
            .filter_map(|line| line.split_once(" = "))
            .filter(|(_, entity)| entity.starts_with(&format!("{kind}(")))
            .map(|(reference, _)| reference.to_owned())
            .collect()
    }

    pub fn surface(&mut self, color: [f64; 3]) -> String {
        let [r, g, b] = color;
        let color = self.add(&format!("COLOUR_RGB('',{r:?},{g:?},{b:?})"));
        let fill = self.add(&format!("FILL_AREA_STYLE_COLOUR('',{color})"));
        let area = self.add(&format!("FILL_AREA_STYLE('',({fill}))"));
        let style = self.add(&format!("SURFACE_STYLE_FILL_AREA({area})"));
        let side = self.add(&format!("SURFACE_SIDE_STYLE('',({style}))"));
        self.add(&format!("SURFACE_STYLE_USAGE(.BOTH.,{side})"))
    }

    /// Colors `item`: a face, a solid or the representation of a part.
    pub fn color(&mut self, item: &str, color: Srgb) {
        self.color_exactly(item, color.map(|code| f64::from(code) / 255.0));
    }

    pub fn color_exactly(&mut self, item: &str, color: [f64; 3]) {
        let surface = self.surface(color);
        let style = self.add(&format!("PRESENTATION_STYLE_ASSIGNMENT(({surface}))"));
        self.add(&format!("STYLED_ITEM('',({style}),{item})"));
    }

    /// Colors what the component `usage` places, of which `item` is a solid.
    pub fn color_placed(&mut self, usage: &str, item: &str, color: Srgb) {
        let surface = self.surface(color.map(|code| f64::from(code) / 255.0));
        let shape = self.add(&format!("PRODUCT_DEFINITION_SHAPE('','',{usage})"));
        let context = self.add("REPRESENTATION_CONTEXT('','')");
        let placed = self.add(&format!("SHAPE_REPRESENTATION('',(),{context})"));
        self.add(&format!(
            "SHAPE_DEFINITION_REPRESENTATION({shape},{placed})"
        ));
        let style = self.add(&format!(
            "PRESENTATION_STYLE_BY_CONTEXT(({surface}),{placed})"
        ));
        self.add(&format!("STYLED_ITEM('',({style}),{item})"));
    }
}
