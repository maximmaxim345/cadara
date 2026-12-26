//! Dividing room between cells, and measuring one of them.

use iced::advanced::widget::Tree;
use iced::Element;

/// The scratch tree of `element`, updated to it.
pub fn scratch_tree<'t, Message>(
    scratch: &'t mut Option<Tree>,
    element: &Element<'_, Message>,
) -> &'t mut Tree {
    match scratch {
        Some(tree) => {
            tree.diff(element);
            tree
        }
        None => scratch.insert(Tree::new(element)),
    }
}

/// The widths of cells with `natural` and `minimum` widths sharing `room`.
pub fn share(natural: &[f32], minimum: &[f32], room: f32) -> Vec<f32> {
    let mut widths = natural.to_vec();
    let mut missing = natural.iter().sum::<f32>() - room;
    let mut flexible: Vec<usize> = (0..natural.len())
        .filter(|&i| minimum[i] < natural[i])
        .collect();
    while missing > 0.5 && !flexible.is_empty() {
        let total: f32 = flexible.iter().map(|&i| widths[i]).sum();
        let mut clamped = false;
        flexible.retain(|&i| {
            let width = widths[i] - missing * widths[i] / total;
            if width < minimum[i] {
                clamped = true;
                false
            } else {
                true
            }
        });
        if clamped {
            for i in 0..widths.len() {
                if !flexible.contains(&i) && widths[i] > minimum[i] {
                    missing -= widths[i] - minimum[i];
                    widths[i] = minimum[i];
                }
            }
        } else {
            for &i in &flexible {
                widths[i] -= missing * widths[i] / total;
            }
            missing = 0.0;
        }
    }
    let shrinkable: f32 = (0..widths.len())
        .filter(|&i| minimum[i] < natural[i])
        .map(|i| widths[i])
        .sum();
    if missing > 0.5 && shrinkable > 0.0 {
        let keep = (1.0 - missing / shrinkable).max(0.0);
        for i in (0..widths.len()).filter(|&i| minimum[i] < natural[i]) {
            widths[i] *= keep;
        }
    }
    widths
}
