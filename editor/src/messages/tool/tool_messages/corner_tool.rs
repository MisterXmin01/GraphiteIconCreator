//! The Corner tool: picks the corners of any vector shape, including booleans and lines with bends, and shapes each one
//! as sharp, round, chamfered, smooth or inverted, with its own radius. The settings live in a Corner Styles node, so they stay editable.

use super::tool_prelude::*;
use crate::consts::{COLOR_OVERLAY_BLUE, COLOR_OVERLAY_BLUE_05, COLOR_OVERLAY_WHITE};
use crate::messages::portfolio::document::graph_operation::utility_types::ModifyInputsContext;
use crate::messages::portfolio::document::overlays::utility_types::OverlayContext;
use crate::messages::portfolio::document::utility_types::document_metadata::LayerNodeIdentifier;
use crate::messages::portfolio::document::utility_types::network_interface::{InputConnector, NodeNetworkInterface};
use crate::messages::tool::common_functionality::graph_modification_utils::NodeGraphLayer;
use graph_craft::document::{NodeId, NodeInput};
use graph_craft::document::value::TaggedValue;
use graphene_std::ATTR_TRANSFORM;
use graphene_std::renderer::Quad;
use graphene_std::vector::{ATTR_CORNER_SITES, CORNER_SITE_STRIDE, CornerSettings, CornerStyle, VectorGeometry, corner_anchors, corner_styles};
use kurbo::{Affine, BezPath};

/// How close the pointer must be to a corner to pick it, in viewport pixels
const PICK_DISTANCE: f64 = 9.;
/// How sharply a path must turn for an anchor to count as a corner, matching the Corner Styles node's default
const MIN_CORNER_ANGLE_DEGREES: f64 = 5.;
/// How far inside a sharp corner its dot sits, in viewport pixels, matching the rectangle's corner dots
const HANDLE_INSET: f64 = 12.;
/// A drag ending closer to the corner than this, in viewport pixels, makes it sharp again
pub(crate) const SHARP_SNAP: f64 = 4.;

#[derive(Default, ExtractField)]
pub struct CornerTool {
	/// The picked corners, by layer and corner number
	selected: Vec<(LayerNodeIdentifier, usize)>,
	/// The style new or dragged sharp corners take, and what the options bar shows when nothing is picked
	style: u32,
	radius: f64,
	drag: Option<CornerDrag>,
	pointer_down: Option<DVec2>,
	/// A box being dragged to pick the corners inside it, from where it began, in viewport space
	marquee: Option<DVec2>,
	/// The shape under the pointer when it was pressed away from any corner, selected if the press ends without a drag
	pending_click: Option<Option<LayerNodeIdentifier>>,
}

/// A corner being dragged to change its radius, with the corners that change along with it
#[derive(Clone, Debug)]
struct CornerDrag {
	/// The dragged corner, in document space
	spot: CornerSpot,
	corners: Vec<(LayerNodeIdentifier, usize)>,
	started: bool,
}

#[impl_message(Message, ToolMessage, Corner)]
#[cfg_attr(feature = "wasm", derive(tsify::Tsify))]
#[derive(PartialEq, Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum CornerToolMessage {
	// Standard messages
	Abort,
	Overlays { context: OverlayContext },
	SelectionChanged,

	// Tool-specific messages
	PointerMove,
	PointerDown,
	PointerUp,
	MakeSharp,
	SelectAllCorners,
	SetStyle { style: u32 },
	SetRadius { radius: f64 },
}

impl ToolMetadata for CornerTool {
	fn icon_name(&self) -> String {
		"VectorCornerTool".into()
	}
	fn tooltip_label(&self) -> String {
		"Corner Tool".into()
	}
	fn tooltip_description(&self) -> String {
		"Picks the corners of the selected shapes (click a shape to select it) and shapes each one as sharp, round, chamfered, smooth or inverted. \
		 Drag a corner to set its radius. Shift-click picks more corners. Works on any path, including boolean shapes and bent lines."
			.into()
	}
	fn tool_type(&self) -> ToolType {
		ToolType::Corner
	}
}

impl ToolEditTarget for CornerTool {
	fn edit_target(&self) -> EditTarget {
		EditTarget::proto_node(corner_styles::IDENTIFIER, Insertion::BesideVectorLayer)
	}
}

impl ToolContextMenu for CornerTool {
	fn context_menu_available(&self) -> bool {
		self.drag.is_none()
	}
}

impl LayoutHolder for CornerTool {
	fn layout(&self) -> Layout {
		let picked = self.selected.len();
		let summary = if picked == 0 {
			"All corners".to_string()
		} else {
			format!("{picked} picked")
		};
		let entries: Vec<RadioEntryData> = CornerStyle::ALL
			.iter()
			.map(|&style| {
				let code = style.code() as u32;
				RadioEntryData::new(style.label())
					.label(style.label())
					.tooltip_label(style.label())
					.on_update(move |_| CornerToolMessage::SetStyle { style: code }.into())
			})
			.collect();
		let widgets = vec![
			TextLabel::new(summary).widget_instance(),
			Separator::new(SeparatorStyle::Related).widget_instance(),
			RadioInput::new(entries).selected_index(Some(self.style)).widget_instance(),
			Separator::new(SeparatorStyle::Related).widget_instance(),
			NumberInput::new(Some(self.radius))
				.label("Radius")
				.unit(" px")
				.min(0.)
				.on_update(|input: &NumberInput| CornerToolMessage::SetRadius { radius: input.value.unwrap_or_default() }.into())
				.widget_instance(),
			Separator::new(SeparatorStyle::Unrelated).widget_instance(),
			TextButton::new("Pick All")
				.tooltip_description("Picks every corner of the selected shapes.")
				.on_update(|_| CornerToolMessage::SelectAllCorners.into())
				.widget_instance(),
			TextButton::new("Make Sharp")
				.tooltip_description("Turns the picked corners (or all, when none are picked) back into sharp corners.")
				.on_update(|_| CornerToolMessage::MakeSharp.into())
				.widget_instance(),
		];
		Layout(vec![LayoutGroup::row(widgets)])
	}
}

impl ToolTransition for CornerTool {
	fn event_to_message_map(&self) -> EventToMessageMap {
		EventToMessageMap {
			tool_abort: Some(CornerToolMessage::Abort.into()),
			selection_changed: Some(CornerToolMessage::SelectionChanged.into()),
			overlay_provider: Some(|context| CornerToolMessage::Overlays { context }.into()),
			..Default::default()
		}
	}
}

#[message_handler_data]
impl<'a> MessageHandler<ToolMessage, &mut ToolActionMessageContext<'a>> for CornerTool {
	fn process_message(&mut self, message: ToolMessage, responses: &mut VecDeque<Message>, context: &mut ToolActionMessageContext<'a>) {
		match message {
			ToolMessage::UpdateHints => {
				HintData(vec![
					HintGroup(vec![HintInfo::mouse(MouseMotion::Lmb, "Pick Corner / Select Shape"), HintInfo::keys([Key::Shift], "Pick More").prepend_plus()]),
					HintGroup(vec![HintInfo::mouse(MouseMotion::LmbDrag, "Drag Dot Inward to Round, Back to Sharpen")]),
					HintGroup(vec![HintInfo::mouse(MouseMotion::LmbDrag, "Drag Box to Pick Corners")]),
					HintGroup(vec![HintInfo::keys([Key::Delete], "Make Sharp")]),
				])
				.send_layout(responses);
				return;
			}
			ToolMessage::UpdateCursor => {
				responses.add(FrontendMessage::UpdateMouseCursor { cursor: MouseCursorIcon::Default });
				return;
			}
			_ => {}
		}
		let ToolMessage::Corner(message) = message else { return };
		if self.radius == 0. && self.style == 0 {
			self.style = CornerStyle::Round.code() as u32;
			self.radius = 4.;
		}
		let pointer = context.input.mouse.position;

		match message {
			CornerToolMessage::Overlays { context: mut overlay_context } => self.draw(context.document, &mut overlay_context, pointer),
			CornerToolMessage::SelectionChanged => {
				let layers = editable_layers(context.document);
				let before = self.selected.len();
				self.selected.retain(|(layer, _)| layers.contains(layer));
				if self.selected.len() != before {
					self.send_layout(responses, LayoutTarget::ToolOptions);
				}
			}
			CornerToolMessage::PointerMove => {
				if self.pending_click.is_some() && self.pointer_down.is_some_and(|start| start.distance(pointer) >= 4.) {
					self.pending_click = None;
					self.marquee = self.pointer_down;
				}
				if let Some(drag) = &mut self.drag {
					let document = &mut *context.document;
					let to_viewport = document.metadata().document_to_viewport;
					let pointer_document = to_viewport.inverse().transform_point2(pointer);
					// Only the distance into the corner counts: dragging back onto the corner, or outside it, makes it sharp again
					let depth = (pointer_document - drag.spot.site).dot(drag.spot.inward);
					let zoom = to_viewport.transform_vector2(DVec2::X).length();
					let radius = if depth * zoom <= SHARP_SNAP { 0. } else { depth * (drag.spot.angle / 2.).sin() };
					if !drag.started {
						if self.pointer_down.is_some_and(|start| start.distance(pointer) < 3.) {
							return;
						}
						drag.started = true;
						responses.add(DocumentMessage::StartTransaction);
					}
					let corners = drag.corners.clone();
					let style = if self.style == 0 { CornerStyle::Round } else { CornerStyle::from_code(self.style as f64) };
					update_corners(
						document,
						&corners,
						|settings, corner| {
							let (current, _) = settings.get(corner);
							let style = if radius == 0. {
								CornerStyle::Sharp
							} else if current == CornerStyle::Sharp {
								style
							} else {
								current
							};
							settings.set(corner, style, radius);
						},
						responses,
					);
					self.radius = (radius * 100.).round() / 100.;
					self.send_layout(responses, LayoutTarget::ToolOptions);
				}
				responses.add(OverlaysMessage::Draw);
			}
			CornerToolMessage::PointerDown => {
				self.pointer_down = Some(pointer);
				let shift = context.input.keyboard.key(Key::Shift);
				let document = &*context.document;
				if let Some(spot) = pick_corner(document, pointer) {
					let (layer, corner) = (spot.layer, spot.corner);
					let key = (layer, corner);
					if shift {
						if let Some(index) = self.selected.iter().position(|&picked| picked == key) {
							self.selected.remove(index);
						} else {
							self.selected.push(key);
						}
					} else if !self.selected.contains(&key) {
						self.selected = vec![key];
					}
					// Dragging a picked corner changes every picked corner, and any other corner only itself
					let corners = if self.selected.contains(&key) { self.selected.clone() } else { vec![key] };
					self.drag = Some(CornerDrag { spot, corners, started: false });
					if let Some((style, radius)) = corner_value(document, layer, corner) {
						if style != CornerStyle::Sharp {
							self.style = style.code() as u32;
							self.radius = radius;
						}
					}
				} else {
					// A click selects the shape under it (so its corners can be picked), and a drag picks the corners inside its box
					let clicked = document.click(context.input, context.viewport).map(|layer| outermost_shape(document, layer));
					self.pending_click = Some(clicked);
				}
				self.send_layout(responses, LayoutTarget::ToolOptions);
				responses.add(OverlaysMessage::Draw);
			}
			CornerToolMessage::PointerUp => {
				if let Some(drag) = self.drag.take()
					&& drag.started
				{
					responses.add(DocumentMessage::EndTransaction);
				}
				let shift = context.input.keyboard.key(Key::Shift);
				if let Some(start) = self.marquee.take() {
					let document = &*context.document;
					let (min, max) = (start.min(pointer), start.max(pointer));
					if !shift {
						self.selected.clear();
					}
					let to_viewport = document.metadata().document_to_viewport;
					for spot in editable_layers(document).into_iter().flat_map(|layer| corner_spots(document, layer)) {
						let position = to_viewport.transform_point2(spot.site);
						let key = (spot.layer, spot.corner);
						if position.cmpge(min).all() && position.cmple(max).all() && !self.selected.contains(&key) {
							self.selected.push(key);
						}
					}
					self.send_layout(responses, LayoutTarget::ToolOptions);
				}
				if let Some(clicked) = self.pending_click.take() {
					if !shift {
						self.selected.clear();
					}
					match clicked {
						Some(layer) => responses.add(NodeGraphMessage::SelectedNodesSet { nodes: vec![layer.to_node()] }),
						None if !shift => responses.add(NodeGraphMessage::SelectedNodesSet { nodes: Vec::new() }),
						None => {}
					}
					self.send_layout(responses, LayoutTarget::ToolOptions);
				}
				self.pointer_down = None;
				responses.add(OverlaysMessage::Draw);
			}
			CornerToolMessage::Abort => {
				if let Some(drag) = self.drag.take()
					&& drag.started
				{
					responses.add(DocumentMessage::AbortTransaction);
				} else if self.marquee.take().is_some() || self.pending_click.take().is_some() {
				} else if !self.selected.is_empty() {
					self.selected.clear();
					self.send_layout(responses, LayoutTarget::ToolOptions);
				}
				self.pointer_down = None;
				responses.add(OverlaysMessage::Draw);
			}
			CornerToolMessage::SelectAllCorners => {
				let document = &*context.document;
				self.selected = editable_layers(document)
					.into_iter()
					.flat_map(|layer| (0..corner_spots(document, layer).len()).map(move |corner| (layer, corner)))
					.collect();
				self.send_layout(responses, LayoutTarget::ToolOptions);
				responses.add(OverlaysMessage::Draw);
			}
			CornerToolMessage::SetStyle { style } => {
				self.style = style;
				let style = CornerStyle::from_code(style as f64);
				let radius = self.radius;
				self.apply(context.document, "Changed Corner Style", responses, |settings, corner| {
					let (_, current_radius) = settings.get(corner);
					let radius = if current_radius > 0. { current_radius } else { radius };
					settings.set(corner, style, radius);
				});
			}
			CornerToolMessage::SetRadius { radius } => {
				self.radius = radius.max(0.);
				let fallback_style = if self.style == 0 { CornerStyle::Round } else { CornerStyle::from_code(self.style as f64) };
				self.apply(context.document, "Changed Corner Radius", responses, |settings, corner| {
					let (current, _) = settings.get(corner);
					let style = if current == CornerStyle::Sharp { fallback_style } else { current };
					settings.set(corner, style, radius.max(0.));
				});
			}
			CornerToolMessage::MakeSharp => {
				self.style = 0;
				self.apply(context.document, "Made Corners Sharp", responses, |settings, corner| settings.set(corner, CornerStyle::Sharp, 0.));
			}
		}
	}

	fn actions(&self) -> ActionList {
		if self.drag.is_some() {
			actions!(CornerToolMessageDiscriminant; PointerMove, PointerUp, Abort)
		} else {
			actions!(CornerToolMessageDiscriminant; PointerMove, PointerDown, PointerUp, Abort, MakeSharp)
		}
	}
}

impl CornerTool {
	/// Changes the picked corners, or every corner of the selected shapes when none are picked, as one undo step
	fn apply(&mut self, document: &mut DocumentMessageHandler, action: &str, responses: &mut VecDeque<Message>, change: impl Fn(&mut CornerSettings, usize)) {
		let corners: Vec<(LayerNodeIdentifier, usize)> = if self.selected.is_empty() {
			editable_layers(document)
				.into_iter()
				.flat_map(|layer| (0..corner_spots(document, layer).len()).map(move |corner| (layer, corner)))
				.collect()
		} else {
			self.selected.clone()
		};
		if corners.is_empty() {
			self.send_layout(responses, LayoutTarget::ToolOptions);
			return;
		}
		responses.add(DocumentMessage::AddTransaction);
		responses.add(DocumentMessage::NameInteraction { action: action.into() });
		update_corners(document, &corners, change, responses);
		self.send_layout(responses, LayoutTarget::ToolOptions);
	}

	fn draw(&self, document: &DocumentMessageHandler, overlay_context: &mut OverlayContext, pointer: DVec2) {
		let hovered = if self.drag.is_none() && self.marquee.is_none() {
			pick_corner(document, pointer).map(|spot| (spot.layer, spot.corner))
		} else {
			None
		};
		let to_viewport = document.metadata().document_to_viewport;
		for layer in editable_layers(document) {
			let settings = layer_settings(document, layer);
			for spot in corner_spots(document, layer) {
				let (style, radius) = settings.get(spot.corner);
				let styled = style != CornerStyle::Sharp;
				let key = (spot.layer, spot.corner);
				let fill = if self.selected.contains(&key) || hovered == Some(key) { COLOR_OVERLAY_BLUE } else { COLOR_OVERLAY_WHITE };
				// Each corner's dot sits inside it, where its rounding's center is (or a little inside a sharp corner), as on rectangles
				let position = handle_position(document, &spot, if styled { radius } else { 0. });
				overlay_context.line(to_viewport.transform_point2(spot.site), position, Some(COLOR_OVERLAY_BLUE), Some(1.));
				if styled {
					overlay_context.square(position, Some(8.), Some(fill), Some(COLOR_OVERLAY_BLUE));
				} else {
					overlay_context.circle(position, 4.5, Some(fill), Some(COLOR_OVERLAY_BLUE));
				}
			}
		}
		if let Some(start) = self.marquee {
			let quad = Quad::from_box([start.min(pointer), start.max(pointer)]);
			overlay_context.dashed_quad(quad, Some(COLOR_OVERLAY_BLUE), Some(COLOR_OVERLAY_BLUE_05), Some(4.), Some(4.), None);
		}
	}
}

/// A corner of a shape, in document space
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CornerSpot {
	pub layer: LayerNodeIdentifier,
	/// The corner's number, as the Corner Styles node counts them
	pub corner: usize,
	pub site: DVec2,
	/// Unit direction into the side the corner rounds on
	pub inward: DVec2,
	/// Interior angle, in radians
	pub angle: f64,
}

/// Where a corner's dot goes in the viewport for a given radius: at its rounding's center, but at least a little inside the corner
pub(crate) fn handle_position(document: &DocumentMessageHandler, spot: &CornerSpot, radius: f64) -> DVec2 {
	let to_viewport = document.metadata().document_to_viewport;
	let zoom = to_viewport.transform_vector2(DVec2::X).length();
	let center_distance = radius.max(0.) / (spot.angle / 2.).sin().max(1e-3);
	let direction = to_viewport.transform_vector2(spot.inward).normalize_or_zero();
	to_viewport.transform_point2(spot.site) + direction * (center_distance * zoom).max(HANDLE_INSET)
}

/// The selected shapes whose corners can be picked
fn editable_layers(document: &DocumentMessageHandler) -> Vec<LayerNodeIdentifier> {
	let interface = &document.network_interface;
	interface
		.selected_nodes()
		.selected_visible_and_unlocked_layers(interface)
		.filter(|layer| !interface.is_artboard(&layer.to_node(), &[]) && document.metadata().layer_vector_data.contains_key(layer))
		.take(16)
		.collect()
}

/// The outermost layer holding the clicked one, short of an artboard, so a click on a boolean's part picks the whole boolean shape
fn outermost_shape(document: &DocumentMessageHandler, layer: LayerNodeIdentifier) -> LayerNodeIdentifier {
	let metadata = document.metadata();
	let interface = &document.network_interface;
	let mut outermost = layer;
	while let Some(parent) = outermost.parent(metadata) {
		if parent == LayerNodeIdentifier::ROOT_PARENT || interface.is_artboard(&parent.to_node(), &[]) {
			break;
		}
		outermost = parent;
	}
	outermost
}

/// The layer's Corner Styles node, if it has one
fn styles_node(interface: &NodeNetworkInterface, layer: LayerNodeIdentifier) -> Option<NodeId> {
	NodeGraphLayer::new(layer, interface).upstream_node_id_from_protonode(corner_styles::IDENTIFIER)
}

pub(crate) fn layer_settings(document: &DocumentMessageHandler, layer: LayerNodeIdentifier) -> CornerSettings {
	let interface = &document.network_interface;
	let Some(node) = styles_node(interface, layer) else { return CornerSettings::default() };
	match interface.document_network().nodes.get(&node).and_then(|node| node.inputs.get(1)).and_then(|input| input.as_value()) {
		Some(TaggedValue::Numbers(numbers)) => CornerSettings::from_numbers(numbers.as_slice()),
		_ => CornerSettings::default(),
	}
}

fn corner_value(document: &DocumentMessageHandler, layer: LayerNodeIdentifier, corner: usize) -> Option<(CornerStyle, f64)> {
	styles_node(&document.network_interface, layer).map(|_| layer_settings(document, layer).get(corner))
}

/// A layer's corners, numbered as the Corner Styles node numbers them
pub(crate) fn corner_spots(document: &DocumentMessageHandler, layer: LayerNodeIdentifier) -> Vec<CornerSpot> {
	let Some(item) = document.metadata().layer_vector_data.get(&layer) else { return Vec::new() };
	let to_document = document.metadata().transform_to_document(layer);
	let spot = |corner: usize, position: DVec2, inward: DVec2, angle: f64| CornerSpot {
		layer,
		corner,
		site: to_document.transform_point2(position),
		inward: to_document.transform_vector2(inward).try_normalize().unwrap_or(DVec2::X),
		angle,
	};

	// With a Corner Styles node, the corners it found before shaping them are recorded on its output
	if styles_node(&document.network_interface, layer).is_some()
		&& let Some(sites) = item.attribute::<Vec<f64>>(ATTR_CORNER_SITES)
	{
		return sites
			.chunks_exact(CORNER_SITE_STRIDE)
			.enumerate()
			.map(|(corner, values)| spot(corner, DVec2::new(values[0], values[1]), DVec2::new(values[2], values[3]), values[4]))
			.collect();
	}
	let transform: DAffine2 = item.attribute_cloned_or_default(ATTR_TRANSFORM);
	if !transform.matrix2.determinant().is_normal() {
		return Vec::new();
	}
	let geometry = VectorGeometry::from_item(item);
	let affine = Affine::new(transform.to_cols_array());
	let bezpaths: Vec<BezPath> = geometry
		.stroke_bezpath_iter()
		.map(|mut bezpath| {
			bezpath.apply_affine(affine);
			bezpath
		})
		.collect();
	let inverse = transform.inverse();
	corner_anchors(&bezpaths, MIN_CORNER_ANGLE_DEGREES.to_radians())
		.into_iter()
		.enumerate()
		.map(|(corner, anchor)| spot(corner, inverse.transform_point2(anchor.position), inverse.transform_vector2(anchor.inward), anchor.angle))
		.collect()
}

/// The corner whose dot (or point) is nearest the pointer
fn pick_corner(document: &DocumentMessageHandler, pointer: DVec2) -> Option<CornerSpot> {
	let to_viewport = document.metadata().document_to_viewport;
	let mut best: Option<(CornerSpot, f64)> = None;
	for layer in editable_layers(document) {
		let settings = layer_settings(document, layer);
		for spot in corner_spots(document, layer) {
			let (style, radius) = settings.get(spot.corner);
			let dot = handle_position(document, &spot, if style == CornerStyle::Sharp { 0. } else { radius });
			let distance = dot.distance(pointer).min(to_viewport.transform_point2(spot.site).distance(pointer));
			if distance <= PICK_DISTANCE && best.is_none_or(|(_, best_distance)| distance < best_distance) {
				best = Some((spot, distance));
			}
		}
	}
	best.map(|(spot, _)| spot)
}

/// Rewrites the Corner Styles settings of each layer the corners belong to, adding the node where it's missing
pub(crate) fn update_corners(document: &mut DocumentMessageHandler, corners: &[(LayerNodeIdentifier, usize)], change: impl Fn(&mut CornerSettings, usize), responses: &mut VecDeque<Message>) {
	let mut layers: Vec<LayerNodeIdentifier> = corners.iter().map(|(layer, _)| *layer).collect();
	layers.dedup();
	layers.sort_by_key(|layer| layer.to_node().0);
	layers.dedup();
	for layer in layers {
		let mut settings = layer_settings(document, layer);
		for &(_, corner) in corners.iter().filter(|(corner_layer, _)| *corner_layer == layer) {
			change(&mut settings, corner);
		}
		let numbers = settings.to_numbers();
		let Some(mut modify) = ModifyInputsContext::new_with_layer(layer, &mut document.network_interface, responses) else { continue };
		let Some(node) = modify.existing_proto_node_id(corner_styles::IDENTIFIER, true) else { continue };
		modify.set_input_with_refresh(InputConnector::node(node, corner_styles::SettingsInput), NodeInput::value(TaggedValue::Numbers(numbers), false), true);
	}
	responses.add(NodeGraphMessage::RunDocumentGraph);
}
