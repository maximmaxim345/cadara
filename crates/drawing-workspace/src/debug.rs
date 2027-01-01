//! Debug driver messages and dumps of the Drawing workspace.

use crate::boundary::DialogMessage;
use crate::dialog::List;
use crate::dimension_dialog::{DimensionMessage, DECIMALS, KINDS};
use crate::dimension_text::{Off, Part, WrittenMessage};
use crate::explosion::{explosion_of, explosions_of};
use crate::export::{ExportMessage, Format};
use crate::list_dialog::ListMessage;
use crate::panels::misfit_text;
use crate::sheet_dialog::{SheetMessage, PAPERS};
use crate::sheet_view::{Place, PlacedBalloon, PlacedList, PlacedNote, SheetState};
use crate::title_dialog::FIELDS;
use crate::view_dialog::{ViewMessage, SIDES};
use crate::{DrawingWorkspace, Message, ViewCx};
use drawing_module::{
    view_name, Area, Direction, Drawing, Finite, LengthUnit, ProjectionAngle, Scale, TitleField,
};
use model_io::page::{Pen, Text, TextAs};
use model_io::sheet::scale_name;
use uuid::Uuid;

fn format_named(extension: &str) -> Option<Format> {
    [Format::Pdf, Format::Dxf]
        .into_iter()
        .find(|format| format.extension() == extension)
}

/// A line per note of the sheet on screen.
fn note_lines(state: &SheetState) -> Vec<String> {
    let line = |(note, lines): (&PlacedNote, Vec<Text>)| {
        let at = state.on_screen(lines.first().map_or(note.at, |line| line.at));
        let chosen = state.selected == Some(note.id);
        format!(
            "note {:?} screen=({:.1}, {:.1}){}",
            lines.iter().map(Text::words).collect::<Vec<_>>(),
            at.x,
            at.y,
            if chosen { " selected" } else { "" },
        )
    };
    state.notes().map(line).collect()
}

/// A line per parts list of the sheet on screen, and one per number on a view.
fn list_lines(state: &SheetState) -> Vec<String> {
    let mark = |id| {
        if state.selected == Some(id) {
            " selected"
        } else {
            ""
        }
    };
    let list = |(list, by): (&PlacedList, Place)| {
        let words: Vec<_> = list.table.texts.iter().map(Text::words).collect();
        let area = list.table.area().unwrap_or(Area {
            low: [0.0; 2],
            high: [0.0; 2],
        });
        let at = state.on_screen([0, 1].map(|axis| area.middle()[axis] + by[axis]));
        format!(
            "parts list {words:?} columns={} left over={} from=({:.2}, {:.2}) to=({:.2}, {:.2}) screen=({:.1}, {:.1}){}",
            list.table.areas.len(),
            list.table.left_over,
            area.low[0] + by[0],
            area.low[1] + by[1],
            area.high[0] + by[0],
            area.high[1] + by[1],
            at.x,
            at.y,
            mark(list.id),
        )
    };
    let balloon = |(placed, middle): (PlacedBalloon, Place)| {
        let on = |at: Place| [0, 1].map(|axis| at[axis] + middle[axis]);
        let (at, tip) = (on(placed.balloon.at), on(placed.balloon.tip));
        let screen = state.on_screen(at);
        format!(
            "balloon {} at=({:.2}, {:.2}) to=({:.2}, {:.2}) screen=({:.1}, {:.1}){}",
            placed.balloon.number,
            at[0],
            at[1],
            tip[0],
            tip[1],
            screen.x,
            screen.y,
            mark(placed.id),
        )
    };
    (state.lists().map(list))
        .chain(state.balloons().map(balloon))
        .collect()
}

impl DrawingWorkspace {
    /// Maps a debug command name to a message of the drawing. Sheets count from 0, and so do views
    /// over all sheets.
    pub(crate) fn debug_drawing_message(
        &self,
        cx: &ViewCx<'_>,
        name: &str,
        arg: &str,
    ) -> Option<Message> {
        let nth = || -> Option<Uuid> {
            let sheets = Self::drawing(cx.view, self.data).sheets().iter();
            let mut all = sheets.flat_map(drawing_module::Sheet::views);
            Some(all.nth(arg.parse().ok()?)?.id)
        };
        let view = |message| Message::Dialog(DialogMessage::View(message));
        let on = || match arg {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        };
        let named = |name: &str| name.eq_ignore_ascii_case(arg);
        Some(match name {
            "baseview" => Message::AddView,
            "sideview" => Message::AddSide,
            "viewlist" => Message::Dialog(DialogMessage::List(match arg {
                "sources" => List::Sources,
                "exploded" => List::Explosions,
                "parts" => List::Parts,
                "views" => List::Views,
                "scales" => List::Scales,
                "papers" => List::Papers,
                _ => return None,
            })),
            "viewsource" => {
                let documents = Self::drawable(cx);
                let listed = documents.get(arg.parse::<usize>().ok()?)?;
                view(ViewMessage::Show(listed.data))
            }
            "viewexploded" => view(ViewMessage::Explode(self.debug_explosion(cx, arg)?)),
            "section" => Message::AddSection,
            "sectionline" => {
                let mut words = arg.split_whitespace();
                let sheets = Self::drawing(cx.view, self.data).sheets().iter();
                let mut views = sheets.flat_map(drawing_module::Sheet::views);
                let of = views.nth(words.next()?.parse().ok()?)?.id;
                let along = |along: &str| Finite::try_from(along.parse::<f64>().ok()?).ok();
                let mut place = || {
                    let (x, y) = words.next()?.split_once(',')?;
                    Some([along(x)?, along(y)?])
                };
                view(ViewMessage::Line(of, [place()?, place()?]))
            }
            "sectionflip" => view(ViewMessage::Flip),
            "sectiondraw" => view(ViewMessage::Draw),
            "viewpart" if arg == "all" => view(ViewMessage::AllParts),
            "viewpart" => view(ViewMessage::Part(self.debug_part(cx, arg)?)),
            "viewfrom" => {
                let direction = Direction::ALL.into_iter().find(|d| named(d.name()))?;
                view(ViewMessage::From(direction))
            }
            "viewside" => {
                let (_, side) = SIDES.iter().find(|(name, _)| named(name))?;
                view(ViewMessage::Side(*side))
            }
            "viewof" => view(ViewMessage::Of(nth()?)),
            "hidden" => view(ViewMessage::Hidden(on()?)),
            "tangent" => view(ViewMessage::Smooth(on()?)),
            "centers" => view(ViewMessage::Centers(on()?)),
            "axes" => view(ViewMessage::Axes(on()?)),
            "scale" if arg.is_empty() => Message::Dialog(DialogMessage::Scale(None)),
            "scale" => {
                let (paper, model) = arg.split_once(':')?;
                let scale = Scale::new(paper.parse().ok()?, model.parse().ok()?)?;
                Message::Dialog(DialogMessage::Scale(Some(scale)))
            }
            "typescale" => Message::Dialog(DialogMessage::TypeScale(arg.into())),
            "submitscale" => Message::Dialog(DialogMessage::SubmitScale),
            "export" => Message::Export(match arg.split_once(':') {
                None => ExportMessage::Open,
                Some((format, path)) => ExportMessage::SaveTo(format_named(format)?, path.into()),
            }),
            "exportformat" => Message::Export(ExportMessage::Format(format_named(arg)?)),
            "exportsheets" => Message::Export(ExportMessage::All(match arg {
                "all" => true,
                "shown" => false,
                _ => return None,
            })),
            "exportcontents" if arg == "sheet" => Message::Export(ExportMessage::View(None)),
            "exportcontents" => Message::Export(ExportMessage::View(Some(nth()?))),
            "exportto" => Message::Export(ExportMessage::To(arg.into())),
            "exportlist" => Message::Export(ExportMessage::List),
            "exporttext" => Message::Export(ExportMessage::Text(match arg {
                "text" => TextAs::Text,
                "lines" => TextAs::Lines,
                _ => return None,
            })),
            "cancel" if self.export.is_some() => Message::Export(ExportMessage::Close),
            "accept" => Message::Dialog(DialogMessage::Accept),
            "cancel" => Message::Dialog(DialogMessage::Cancel),
            "selectview" => Message::Select(nth()?),
            "editview" => Message::EditView(nth()?),
            "deleteview" => Message::Delete(nth()?),
            "opensource" => Message::OpenSource(nth()?),
            "fit" => Message::Fit,
            _ => return self.debug_sheet_message(cx, name, arg),
        })
    }

    /// The messages of the sheets and their dialog.
    fn debug_sheet_message(&self, cx: &ViewCx<'_>, name: &str, arg: &str) -> Option<Message> {
        let nth_sheet = || -> Option<Uuid> {
            let sheets = Self::drawing(cx.view, self.data).sheets();
            Some(sheets.get(arg.parse::<usize>().ok()?)?.id)
        };
        let sheet = |message| Message::Dialog(DialogMessage::Sheet(message));
        let named = |name: &str| name.eq_ignore_ascii_case(arg);
        Some(match name {
            "newsheet" => Message::AddSheet,
            "showsheet" => Message::ShowSheet(nth_sheet()?),
            "editsheet" if arg.is_empty() => Message::EditSheet(self.sheet(cx)?.id),
            "editsheet" => Message::EditSheet(nth_sheet()?),
            "typesheetname" => sheet(SheetMessage::Name(arg.into())),
            "movesheet" => Message::MoveSheet(self.sheet(cx)?.id, arg.parse().ok()?),
            "deletesheet" => Message::Delete(nth_sheet()?),
            "edittitle" => Message::EditTitle,
            "angle" => sheet(SheetMessage::Angle(match arg {
                "first" => ProjectionAngle::First,
                "third" => ProjectionAngle::Third,
                _ => return None,
            })),
            "lengths" => sheet(SheetMessage::Length(match arg {
                "mm" => LengthUnit::Millimeters,
                "inch" => LengthUnit::Inches,
                _ => return None,
            })),
            "paper" if named("custom") => sheet(SheetMessage::Custom),
            "paper" => {
                let paper = PAPERS
                    .into_iter()
                    .find(|paper| model_io::sheet::paper_name(*paper).is_some_and(named))?;
                sheet(SheetMessage::Paper(paper))
            }
            "landscape" => sheet(SheetMessage::Landscape(match arg {
                "on" => true,
                "off" => false,
                _ => return None,
            })),
            "typewidth" => sheet(SheetMessage::TypeSide(0, arg.into())),
            "typeheight" => sheet(SheetMessage::TypeSide(1, arg.into())),
            _ => return self.debug_written_message(cx, name, arg),
        })
    }

    /// The messages of the title block and of dimensions and notes, which count from 0 over all
    /// sheets.
    fn debug_written_message(&self, cx: &ViewCx<'_>, name: &str, arg: &str) -> Option<Message> {
        let sheets = || Self::drawing(cx.view, self.data).sheets().iter();
        let index = || arg.parse::<usize>().ok();
        let dimension = || {
            let mut all = sheets().flat_map(drawing_module::Sheet::dimensions);
            Some(all.nth(index()?)?.id)
        };
        let note = || {
            let mut all = sheets().flat_map(drawing_module::Sheet::notes);
            Some(all.nth(index()?)?.id)
        };
        let list = || {
            let mut all = sheets().flat_map(drawing_module::Sheet::parts_tables);
            Some(all.nth(index()?)?.id)
        };
        let listed = |message| Message::Dialog(DialogMessage::PartsList(message));
        let measure = |message| Message::Dialog(DialogMessage::Dimension(message));
        let named = |name: &str| name.eq_ignore_ascii_case(arg);
        Some(match name {
            "typetitle" => {
                let (name, text) = arg.split_once('=')?;
                let known = |(known, _): &&(&str, TitleField)| known.eq_ignore_ascii_case(name);
                let (_, field) = FIELDS.iter().find(known)?;
                Message::Dialog(DialogMessage::Title(*field, text.into()))
            }
            "dimension" => Message::AddDimension,
            "dimkind" => {
                let (_, kind) = KINDS.iter().find(|(name, _)| named(name))?;
                measure(DimensionMessage::Kind(*kind))
            }
            "decimals" => {
                let (_, decimals) = DECIMALS.iter().find(|(name, _)| named(name))?;
                measure(DimensionMessage::Decimals(*decimals))
            }
            "dimensionmore" => measure(DimensionMessage::Written(WrittenMessage::Fold)),
            "tolerance" => measure(DimensionMessage::Written(WrittenMessage::Off(match arg {
                "none" => Off::None,
                "symmetric" => Off::Symmetric,
                "limits" => Off::Limits,
                "fit" => Off::Fit,
                _ => return None,
            }))),
            "dimnumber" => measure(DimensionMessage::Written(WrittenMessage::Own(match arg {
                "measured" => false,
                "own" => true,
                _ => return None,
            }))),
            "typedimension" => {
                let (part, typed) = arg.split_once('=')?;
                let part = match part {
                    "symmetric" => Part::Symmetric,
                    "upper" => Part::Upper,
                    "lower" => Part::Lower,
                    "fit" => Part::Fit,
                    "before" => Part::Before,
                    "after" => Part::After,
                    "text" => Part::Instead,
                    _ => return None,
                };
                let typed = WrittenMessage::Type(part, typed.into());
                measure(DimensionMessage::Written(typed))
            }
            "looksright" if arg.is_empty() => measure(DimensionMessage::LooksRight),
            "looksright" => Message::LooksRight(dimension()?),
            "pickagain" if arg.is_empty() => measure(DimensionMessage::PickAgain),
            "pickagain" => Message::PickAgain(dimension()?),
            "selectdimension" => Message::Select(dimension()?),
            "editdimension" => Message::EditDimension(dimension()?),
            "deletedimension" => Message::Delete(dimension()?),
            "note" => Message::AddNote,
            "typenote" => {
                let (line, text) = arg.split_once('=')?;
                let line = line.parse::<usize>().ok()?.checked_sub(1)?;
                Message::Dialog(DialogMessage::Note(line, text.into()))
            }
            "partslist" => Message::AddPartsList,
            "selectpartslist" => Message::Select(list()?),
            "editpartslist" => Message::EditPartsList(list()?),
            "deletepartslist" => Message::Delete(list()?),
            "balloons" => listed(ListMessage::Balloons(match arg {
                "on" => true,
                "off" => false,
                _ => return None,
            })),
            "listtoblock" => listed(ListMessage::ToBlock),
            "arrangeballoons" => listed(ListMessage::Arrange),
            "selectnote" => Message::Select(note()?),
            "editnote" => Message::EditNote(note()?),
            "deletenote" => Message::Delete(note()?),
            _ => return None,
        })
    }

    /// The exploded view `arg` names for the view of the open dialog, `None` for a name of none.
    #[expect(clippy::option_option, reason = "a view can show none")]
    fn debug_explosion(&self, cx: &ViewCx<'_>, arg: &str) -> Option<Option<Uuid>> {
        if arg == "off" {
            return Some(None);
        }
        let (source, _) = self.preview(cx).seen(self.dialog.as_ref()?.item()?)?;
        let shown = explosions_of(cx.view, source).get(arg.parse::<usize>().ok()?)?;
        Some(Some(shown.id))
    }

    /// The part of the assembly in the view of the open dialog that `arg` counts to from 0.
    fn debug_part(&self, cx: &ViewCx<'_>, arg: &str) -> Option<Uuid> {
        let (source, _) = self.preview(cx).seen(self.dialog.as_ref()?.item()?)?;
        let parts = self.parts_of(cx, source);
        Some(parts.get(arg.parse::<usize>().ok()?)?.0)
    }

    /// Where the view `id` cuts the one it is a section of.
    fn cut_line(drawing: &Drawing, id: Uuid) -> Option<String> {
        let (_, view) = drawing.view(id)?;
        let (_, cut) = view.section()?;
        let of = view_name(drawing, drawing.view(view.parent()?)?.1);
        let [[x1, y1], [x2, y2]] = cut.line.map(|end| end.map(Finite::get));
        let flipped = if cut.flipped { " flipped" } else { "" };
        let whole = cut.whole.len();
        Some(format!(
            " cuts {of} along=({x1:.2}, {y1:.2}) to ({x2:.2}, {y2:.2}){flipped} whole={whole}"
        ))
    }

    pub(crate) fn debug_lines(&self, cx: &ViewCx<'_>) -> Vec<String> {
        let Some(state) = Self::state(cx) else {
            return Vec::new();
        };
        let saved = Self::drawing(cx.view, self.data);
        let drawing = self.preview(cx);
        let mut out = vec![format!(
            "sheets={} shown={:?} zoom={:.3} line asks={} pictures={}",
            drawing.sheets().len(),
            state.sheet.size,
            state.looking().zoom,
            self.lines.asks,
            self.lines.pictures(),
        )];
        if state.sheet.id.is_some() {
            let texts = state.sheet.texts.iter().map(Text::words);
            out.push(format!("texts={:?}", texts.collect::<Vec<_>>()));
        }
        if let Some(refused) = (self.export.as_ref()).and_then(|e| self.export_notes(cx, e).refused)
        {
            out.push(format!("export error={:?}", refused.message()));
        }
        for view in &state.sheet.views {
            let of =
                (view.rail).and_then(|rail| Some(view_name(&drawing, drawing.view(rail.of)?.1)));
            let middle = state.on_screen(view.at);
            let lines = view.picture.0.as_ref();
            let trails = lines.map_or(0, |picture| {
                let trails = picture.strokes.iter().filter(|s| s.pen == Pen::Trail);
                trails.count()
            });
            let apart = drawing.seen(view.id).zip(drawing.explosion(view.id));
            let apart = apart.map(|((source, _), id)| {
                explosion_of(cx.view, source, id).map_or("gone", |shown| &shown.name)
            });
            out.push(format!(
                "view {} scale={} at=({:.2}, {:.2}) size=({:.2}, {:.2}) strokes={} screen=({:.1}, {:.1}){}{}{}{}{}{}{}{}",
                (saved.view(view.id)).map_or_else(|| "draft".into(), |(_, view)| view_name(saved, view)),
                drawing.scale_of(view.id).map_or_else(|| "sheet".into(), scale_name),
                view.at[0],
                view.at[1],
                view.size[0],
                view.size[1],
                lines.map_or(0, |picture| picture.strokes.len()),
                middle.x,
                middle.y,
                (view.label.as_ref())
                    .map_or_else(String::new, |label| format!(" label={}", label.words())),
                of.map_or_else(String::new, |of| format!(" side of {of}")),
                apart.map_or_else(String::new, |name| format!(" exploded={name:?} trails={trails}")),
                Self::cut_line(&drawing, view.id).unwrap_or_default(),
                match drawing.left_out(view.id).len() {
                    0 => String::new(),
                    count => format!(" left out={count}"),
                },
                if state.selected == Some(view.id) { " selected" } else { "" },
                misfit_text(&drawing, view)
                    .map_or_else(String::new, |text| format!(" misfit={text:?}")),
                self.status(view.id)
                    .map_or_else(String::new, |trouble| format!(" trouble={trouble:?}")),
            ));
        }
        for (dimension, mark) in state.marks() {
            let of = drawing.dimension(dimension.id);
            let view = of.and_then(|of| Some(view_name(&drawing, drawing.view(of.view)?.1)));
            let kind = of.map(|of| model_io::dimension::kind_of(&of.measures));
            let ends = mark.text.corners();
            let middle = [0, 1].map(|axis| ends[0][axis].midpoint(ends[2][axis]));
            let at = state.on_screen(middle);
            out.push(format!(
                "dimension {:?} of {} kind={} trust={:?} at=({:.2}, {:.2}) screen=({:.1}, {:.1}){}",
                mark.text.words(),
                view.unwrap_or_else(|| "no view".into()),
                kind.map_or_else(String::new, |kind| format!("{kind:?}")),
                dimension.measured.trust,
                middle[0],
                middle[1],
                at.x,
                at.y,
                if state.selected == Some(dimension.id) {
                    " selected"
                } else {
                    ""
                },
            ));
        }
        out.extend(note_lines(&state));
        out.extend(list_lines(&state));
        out
    }
}
