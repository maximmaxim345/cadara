//! The panels of the side column that are looked up now and then, Views and Parameters, which
//! fold to their title rows where the panels don't fit (`docs/specs/ux-core.md` section 5.1).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookUp {
    Views,
    Parameters,
}

/// Which of the look-up panels the user folded or opened, for the session.
#[derive(Debug, Clone, Copy, Default)]
pub struct LookUps {
    views_folded: bool,
    parameters_folded: bool,
    /// The panel opened or worked in last, which stays open while the panels don't fit.
    opened: Option<LookUp>,
}

impl LookUps {
    const fn folded_mut(&mut self, panel: LookUp) -> &mut bool {
        match panel {
            LookUp::Views => &mut self.views_folded,
            LookUp::Parameters => &mut self.parameters_folded,
        }
    }

    /// Whether the user folded `panel`.
    #[must_use]
    pub const fn folded(&self, panel: LookUp) -> bool {
        match panel {
            LookUp::Views => self.views_folded,
            LookUp::Parameters => self.parameters_folded,
        }
    }

    /// Whether `panel` folds by itself where the panels don't fit.
    #[must_use]
    pub fn folds(&self, panel: LookUp) -> bool {
        !self.folded(panel) && self.opened != Some(panel)
    }

    pub fn fold(&mut self, panel: LookUp) {
        *self.folded_mut(panel) = true;
        self.opened.take_if(|opened| *opened == panel);
    }

    /// Opens `panel`, the other one folding where they don't both fit.
    pub const fn open(&mut self, panel: LookUp) {
        *self.folded_mut(panel) = false;
        self.opened = Some(panel);
    }
}
