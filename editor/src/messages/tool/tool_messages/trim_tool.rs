//! The Trim tool: hovering a path highlights the piece between the nearest places where it crosses other paths (or itself),
//! and clicking cuts that piece away, like the trim command of a CAD program. Join puts the remaining pieces back together into one shape.

use super::tool_prelude::*;
use crate::consts::COLOR_OVERLAY_RED;
use crate::messages::portfolio::document::overlays::utility_types::OverlayContext;
use crate::messages::portfolio::document::utility_types::document_metadata::LayerNodeIdentifier;
use crate::messages::tool::common_functionality::path_geometry::{bezpath_from_segments, document_subpaths, path_layers, replace_layer_paths, subpath_segments};
use graphene_std::vector::algorithms::intersection::filtered_segment_intersections;
use kurbo::{BezPath, ParamCurve, ParamCurveNearest, PathSeg, Point};

/// How close the pointer must be to a path to trim it, in viewport pixels
const HOVER_DISTANCE: f64 = 10.;
/// Crossings closer than this to a segment's end, as a fraction of it, are its end rather than a place to cut
const END_TOLERANCE: f64 = 1e-4;

#[derive(Default, ExtractField)]
pub struct TrimTool {
	hovered: Option<TrimPiece>,
}

/// The piece of a path between two crossings, which a click removes
#[derive(Clone, Debug, PartialEq)]
struct TrimPiece {
	layer: LayerNodeIdentifier,
	subpath: usize,
	segment: usize,
	start: f64,
	end: f64,
	/// The piece itself in document space, for drawing it
	curve: PathSeg,
}

#[impl_message(Message, ToolMessage, Trim)]
#[cfg_attr(feature = "wasm", derive(tsify::Tsify))]
#[derive(PartialEq, Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum TrimToolMessage {
	// Standard messages
	Abort,
	Overlays { context: OverlayContext },

	// Tool-specific messages
	PointerMove,
	Trim,
}

impl ToolMetadata for TrimTool {
	fn icon_name(&self) -> String {
		"VectorTrimTool".into()
	}
	fn tooltip_label(&self) -> String {
		"Trim Tool".into()
	}
	fn tooltip_description(&self) -> String {
		"Click a piece of a path between the places it crosses other paths to cut it away, like the trim command of a CAD program. \
		 Then Join (in the Modify tab) connects the remaining pieces into one continuous shape."
			.into()
	}
	fn tool_type(&self) -> ToolType {
		ToolType::Trim
	}
}

impl ToolEditTarget for TrimTool {
	fn edit_target(&self) -> EditTarget {
		EditTarget::path()
	}
}

impl ToolContextMenu for TrimTool {
	fn context_menu_available(&self) -> bool {
		true
	}
}

impl LayoutHolder for TrimTool {
	fn layout(&self) -> Layout {
		Layout(vec![LayoutGroup::row(vec![
			TextLabel::new("Click a highlighted piece to cut it away").italic(true).widget_instance(),
			Separator::new(SeparatorStyle::Unrelated).widget_instance(),
			TextButton::new("Join Selected")
				.icon("NodeWeld")
				.tooltip_description("Connects the selected paths at their meeting ends into one continuous shape.")
				.on_update(|_| IconSetMessage::JoinSelected.into())
				.widget_instance(),
		])])
	}
}

impl ToolTransition for TrimTool {
	fn event_to_message_map(&self) -> EventToMessageMap {
		EventToMessageMap {
			tool_abort: Some(TrimToolMessage::Abort.into()),
			overlay_provider: Some(|context| TrimToolMessage::Overlays { context }.into()),
			..Default::default()
		}
	}
}

#[message_handler_data]
impl<'a> MessageHandler<ToolMessage, &mut ToolActionMessageContext<'a>> for TrimTool {
	fn process_message(&mut self, message: ToolMessage, responses: &mut VecDeque<Message>, context: &mut ToolActionMessageContext<'a>) {
		match message {
			ToolMessage::UpdateHints => {
				HintData(vec![HintGroup(vec![HintInfo::mouse(MouseMotion::Lmb, "Cut Away the Highlighted Piece")])]).send_layout(responses);
				return;
			}
			ToolMessage::UpdateCursor => {
				responses.add(FrontendMessage::UpdateMouseCursor { cursor: MouseCursorIcon::Crosshair });
				return;
			}
			_ => {}
		}
		let ToolMessage::Trim(message) = message else { return };
		match message {
			TrimToolMessage::Overlays { context: mut overlay_context } => {
				if let Some(piece) = &self.hovered {
					let to_viewport = context.document.metadata().document_to_viewport;
					let samples = 24;
					let mut previous = to_viewport.transform_point2(point(piece.curve.eval(0.)));
					for step in 1..=samples {
						let next = to_viewport.transform_point2(point(piece.curve.eval(step as f64 / samples as f64)));
						overlay_context.line(previous, next, Some(COLOR_OVERLAY_RED), Some(3.));
						previous = next;
					}
				}
			}
			TrimToolMessage::PointerMove => {
				let hovered = hovered_piece(context.document, context.input.mouse.position);
				if hovered != self.hovered {
					self.hovered = hovered;
					responses.add(OverlaysMessage::Draw);
				}
			}
			TrimToolMessage::Trim => {
				let Some(piece) = hovered_piece(context.document, context.input.mouse.position) else { return };
				let document = &mut *context.document;
				let mut subpaths = document_subpaths(document, piece.layer);
				let Some(target) = subpaths.get(piece.subpath).cloned() else { return };
				let replacement = cut_piece(&target, piece.segment, piece.start, piece.end);
				subpaths.splice(piece.subpath..=piece.subpath, replacement);

				responses.add(DocumentMessage::AddTransaction);
				responses.add(DocumentMessage::NameInteraction { action: "Trimmed a Path".into() });
				replace_layer_paths(document, piece.layer, &subpaths, responses);
				responses.add(NodeGraphMessage::RunDocumentGraph);
				self.hovered = None;
				responses.add(OverlaysMessage::Draw);
			}
			TrimToolMessage::Abort => {
				self.hovered = None;
				responses.add(OverlaysMessage::Draw);
			}
		}
	}

	fn actions(&self) -> ActionList {
		actions!(TrimToolMessageDiscriminant; PointerMove, Trim, Abort)
	}
}

fn point(point: Point) -> DVec2 {
	DVec2::new(point.x, point.y)
}

/// The piece of a path under the pointer, bounded by where it crosses any path of the editable layers
fn hovered_piece(document: &DocumentMessageHandler, pointer: DVec2) -> Option<TrimPiece> {
	let to_document = document.metadata().document_to_viewport.inverse();
	let pointer_document = to_document.transform_point2(pointer);
	let tolerance = to_document.transform_vector2(DVec2::new(HOVER_DISTANCE, 0.)).length();
	let target = Point::new(pointer_document.x, pointer_document.y);

	let layers: Vec<(LayerNodeIdentifier, Vec<BezPath>)> = path_layers(document).into_iter().map(|layer| (layer, document_subpaths(document, layer))).collect();

	// The nearest segment to the pointer
	let mut nearest: Option<(LayerNodeIdentifier, usize, usize, PathSeg, f64, f64)> = None;
	for (layer, subpaths) in &layers {
		for (subpath_index, subpath) in subpaths.iter().enumerate() {
			for (segment_index, segment) in subpath.segments().enumerate() {
				let found = segment.nearest(target, 1e-6);
				let distance = found.distance_sq.sqrt();
				if distance <= tolerance && nearest.as_ref().is_none_or(|best| distance < best.5) {
					nearest = Some((*layer, subpath_index, segment_index, segment, found.t, distance));
				}
			}
		}
	}
	let (layer, subpath, segment_index, segment, t, _) = nearest?;

	// Every place that segment crosses another, or its own path
	let mut cuts = vec![0., 1.];
	for (other_layer, subpaths) in &layers {
		for (other_subpath, bezpath) in subpaths.iter().enumerate() {
			for (other_index, other) in bezpath.segments().enumerate() {
				if *other_layer == layer && other_subpath == subpath && other_index == segment_index {
					continue;
				}
				for crossing in filtered_segment_intersections(segment, other, Some(1e-5), Some(1e-5)) {
					if crossing > END_TOLERANCE && crossing < 1. - END_TOLERANCE {
						cuts.push(crossing);
					}
				}
			}
		}
	}
	cuts.sort_by(f64::total_cmp);
	let end_index = cuts.iter().position(|&cut| cut >= t).unwrap_or(cuts.len() - 1).max(1);
	let (start, end) = (cuts[end_index - 1], cuts[end_index]);

	Some(TrimPiece {
		layer,
		subpath,
		segment: segment_index,
		start,
		end,
		curve: segment.subsegment(start..end),
	})
}

/// What's left of a path after the part of one segment between `start` and `end` is cut away
fn cut_piece(bezpath: &BezPath, segment: usize, start: f64, end: f64) -> Vec<BezPath> {
	let (segments, closed) = subpath_segments(bezpath);
	let Some(&cut) = segments.get(segment) else { return vec![bezpath.clone()] };
	let before = (start > END_TOLERANCE).then(|| cut.subsegment(0.0..start));
	let after = (end < 1. - END_TOLERANCE).then(|| cut.subsegment(end..1.0));

	if closed {
		// A closed path opens where the piece was, running from the end of the cut around to its start
		let mut joined = Vec::new();
		joined.extend(after);
		joined.extend_from_slice(&segments[segment + 1..]);
		joined.extend_from_slice(&segments[..segment]);
		joined.extend(before);
		return bezpath_from_segments(&joined, false).into_iter().collect();
	}

	let mut first = segments[..segment].to_vec();
	first.extend(before);
	let mut second: Vec<PathSeg> = after.into_iter().collect();
	second.extend_from_slice(&segments[segment + 1..]);
	[first, second].iter().filter_map(|part| bezpath_from_segments(part, false)).collect()
}

#[cfg(test)]
mod tests {
	use super::cut_piece;
	use kurbo::{BezPath, Rect, Shape};

	#[test]
	fn cutting_a_closed_square_leaves_one_open_path() {
		let square: BezPath = Rect::new(0., 0., 10., 10.).to_path(0.);
		let pieces = cut_piece(&square, 0, 0.3, 0.6);
		assert_eq!(pieces.len(), 1);
		// The three whole sides plus the two leftover parts of the cut side
		assert_eq!(pieces[0].segments().count(), 5);
	}

	#[test]
	fn cutting_the_middle_of_an_open_line_leaves_two_lines() {
		let mut line = BezPath::new();
		line.move_to((0., 0.));
		line.line_to((10., 0.));
		let pieces = cut_piece(&line, 0, 0.4, 0.6);
		assert_eq!(pieces.len(), 2);
	}

	#[test]
	fn cutting_a_whole_open_line_leaves_nothing() {
		let mut line = BezPath::new();
		line.move_to((0., 0.));
		line.line_to((10., 0.));
		assert!(cut_piece(&line, 0, 0., 1.).is_empty());
	}
}
