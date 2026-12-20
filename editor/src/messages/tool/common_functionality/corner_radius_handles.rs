//! Handles drawn just inside each corner of a selected rectangle. Dragging one toward the middle rounds that corner;
//! with Shift held, all four corners take the same radius.

use crate::messages::tool::tool_messages::corner_tool::{CornerSpot, SHARP_SNAP, corner_spots, handle_position, layer_settings, update_corners};
use graphene_std::vector::CornerStyle;
use crate::consts::{COLOR_OVERLAY_BLUE, COLOR_OVERLAY_WHITE};
use crate::messages::portfolio::document::overlays::utility_types::OverlayContext;
use crate::messages::portfolio::document::utility_types::document_metadata::LayerNodeIdentifier;
use crate::messages::prelude::*;
use crate::messages::tool::common_functionality::graph_modification_utils;
use glam::DVec2;
use graph_craft::document::NodeId;
use graph_craft::document::value::TaggedValue;
use graphene_std::NodeParameter;
use graphene_std::vector::generator_nodes::rectangle::{HeightInput, WidthInput};

const CORNER_RADIUS_INPUT_INDEX: usize = 3;
const INDIVIDUAL_CORNERS_INPUT_INDEX: usize = 5;
/// How far inside an unrounded corner its handle sits, in viewport pixels.
const HANDLE_INSET: f64 = 12.;
/// How close the pointer must be to a handle to grab it, in viewport pixels.
const GRAB_DISTANCE: f64 = 7.;
/// Rectangles smaller than this on screen show no handles, so they stay easy to move.
const MIN_SIDE_ON_SCREEN: f64 = 36.;

/// One corner's handle, with everything a drag needs, measured when it was grabbed.
#[derive(Clone, Debug, PartialEq)]
pub struct CornerHandle {
	pub layer: LayerNodeIdentifier,
	pub node: NodeId,
	/// Clockwise from the top left, the order the rectangle's radii are listed in
	pub index: usize,
	/// The handle's viewport position
	pub position: DVec2,
	/// The corner's viewport position
	corner: DVec2,
	/// Viewport unit vectors from the corner along its two sides, toward the rectangle's middle
	along_x: DVec2,
	along_y: DVec2,
	/// Viewport pixels per rectangle unit along each side
	scale_x: f64,
	scale_y: f64,
	/// The largest radius that still fits, in rectangle units
	max_radius: f64,
	/// All four radii when the handle was measured
	pub radii: [f64; 4],
	/// For any shape other than a rectangle: the corner it rounds through a Corner Styles node, and its viewport pixels per document unit
	styled: Option<(CornerSpot, f64)>,
}

impl CornerHandle {
	/// The radius the pointer asks for: how far it is inside the corner, along the nearer side.
	pub fn radius_at(&self, pointer: DVec2) -> f64 {
		if let Some((spot, zoom)) = &self.styled {
			// How far the pointer is into the corner, back onto (or outside) which makes it sharp again
			let depth = (pointer - self.corner).dot(self.along_x);
			return if depth <= SHARP_SNAP { 0. } else { depth / zoom * (spot.angle / 2.).sin() };
		}
		let offset = pointer - self.corner;
		let x = offset.dot(self.along_x) / self.scale_x.max(1e-9);
		let y = offset.dot(self.along_y) / self.scale_y.max(1e-9);
		x.min(y).clamp(0., self.max_radius)
	}

	/// Sets this corner's radius, or every corner's of its shape when `all` is true, rounding any shape's corners through its Corner Styles node.
	pub fn set_radius_in(&self, document: &mut DocumentMessageHandler, radius: f64, all: bool, responses: &mut VecDeque<Message>) {
		let Some((spot, _)) = &self.styled else {
			self.set_radius(radius, all, responses);
			return;
		};
		let radius = (radius * 100.).round() / 100.;
		let corners: Vec<(LayerNodeIdentifier, usize)> = if all {
			(0..corner_spots(document, self.layer).len()).map(|corner| (self.layer, corner)).collect()
		} else {
			vec![(self.layer, spot.corner)]
		};
		update_corners(
			document,
			&corners,
			|settings, corner| {
				let (current, _) = settings.get(corner);
				let style = match (radius == 0., current) {
					(true, _) => CornerStyle::Sharp,
					(false, CornerStyle::Sharp) => CornerStyle::Round,
					(false, style) => style,
				};
				settings.set(corner, style, radius);
			},
			responses,
		);
	}

	/// Sets this rectangle corner's radius, or every corner's when `all` is true.
	pub fn set_radius(&self, radius: f64, all: bool, responses: &mut VecDeque<Message>) {
		let radius = (radius * 100.).round() / 100.;
		let (values, individual) = if all {
			(vec![radius], false)
		} else {
			let mut radii = self.radii;
			radii[self.index] = radius;
			let uniform = radii.iter().all(|&other| (other - radii[0]).abs() < 1e-9);
			if uniform { (vec![radii[0]], false) } else { (radii.to_vec(), true) }
		};
		responses.add(NodeGraphMessage::SetInputValue {
			node_id: self.node,
			input_index: CORNER_RADIUS_INPUT_INDEX,
			value: Box::new(TaggedValue::BoxCorners(values)),
		});
		responses.add(NodeGraphMessage::SetInputValue {
			node_id: self.node,
			input_index: INDIVIDUAL_CORNERS_INPUT_INDEX,
			value: Box::new(TaggedValue::Bool(individual)),
		});
	}
}

/// A layer's Transform node with its scale, if it has no skew (skew can't be moved into a rectangle's size).
fn layer_scale(document: &DocumentMessageHandler, layer: LayerNodeIdentifier) -> Option<(NodeId, DVec2)> {
	use crate::messages::portfolio::document::node_graph::document_node_definitions::DefinitionIdentifier;
	use crate::messages::portfolio::document::utility_types::network_interface::NodeNetworkInterface;
	let interface: &NodeNetworkInterface = &document.network_interface;
	let node = graph_modification_utils::NodeGraphLayer::new(layer, interface).upstream_node_id_from_name(&DefinitionIdentifier::ProtoNode(graphene_std::transform_nodes::transform::IDENTIFIER))?;
	let inputs = &interface.document_network().nodes.get(&node)?.inputs;
	let scale = match inputs.get(graphene_std::transform_nodes::transform::ScaleInput::INDEX)?.as_value()? {
		TaggedValue::DVec2(scale) => *scale,
		_ => return None,
	};
	let skew = match inputs.get(graphene_std::transform_nodes::transform::SkewInput::INDEX).and_then(|input| input.as_value()) {
		Some(TaggedValue::DVec2(skew)) => *skew,
		_ => DVec2::ZERO,
	};
	(skew.abs().max_element() < 1e-9).then_some((node, scale))
}

/// The scale a rectangle layer is drawn at beyond its own width and height, `ONE` if none.
fn rectangle_stretch(document: &DocumentMessageHandler, layer: LayerNodeIdentifier) -> DVec2 {
	layer_scale(document, layer).map_or(DVec2::ONE, |(_, scale)| scale.abs())
}

/// Moves a rectangle layer's scale into its width and height, so its corners round as circles however it was resized.
/// Returns whether anything changed. Must run inside the caller's transaction.
pub fn bake_rectangle_scale(document: &DocumentMessageHandler, layer: LayerNodeIdentifier, responses: &mut VecDeque<Message>) -> bool {
	let Some(rectangle) = graph_modification_utils::get_rectangle_id(layer, &document.network_interface) else {
		return false;
	};
	let Some((transform, scale)) = layer_scale(document, layer) else { return false };
	if (scale.abs() - DVec2::ONE).abs().max_element() < 1e-9 {
		return false;
	}
	let (Some(width), Some(height)) = (number(document, rectangle, WidthInput::INDEX), number(document, rectangle, HeightInput::INDEX)) else {
		return false;
	};
	for (index, value) in [(WidthInput::INDEX, width * scale.x.abs()), (HeightInput::INDEX, height * scale.y.abs())] {
		responses.add(NodeGraphMessage::SetInputValue {
			node_id: rectangle,
			input_index: index,
			value: Box::new(TaggedValue::Number(value)),
		});
	}
	// Keep a mirroring flip, drop the stretch
	let signs = DVec2::new(if scale.x < 0. { -1. } else { 1. }, if scale.y < 0. { -1. } else { 1. });
	responses.add(NodeGraphMessage::SetInputValue {
		node_id: transform,
		input_index: graphene_std::transform_nodes::transform::ScaleInput::INDEX,
		value: Box::new(TaggedValue::DVec2(signs)),
	});
	true
}

fn number(document: &DocumentMessageHandler, node: NodeId, index: usize) -> Option<f64> {
	match document.network_interface.document_network().nodes.get(&node)?.inputs.get(index)?.as_value()? {
		TaggedValue::Number(value) => Some(*value),
		_ => None,
	}
}

/// The four radii of a rectangle node, clockwise from the top left.
pub fn rectangle_radii(document: &DocumentMessageHandler, node: NodeId) -> [f64; 4] {
	let Some(TaggedValue::BoxCorners(values)) = document
		.network_interface
		.document_network()
		.nodes
		.get(&node)
		.and_then(|node| node.inputs.get(CORNER_RADIUS_INPUT_INDEX))
		.and_then(|input| input.as_value())
	else {
		return [0.; 4];
	};
	match values.as_slice() {
		[] => [0.; 4],
		[a] => [*a; 4],
		[a, b] => [*a, *b, *a, *b],
		[a, b, c] => [*a, *b, *c, *b],
		[a, b, c, d, ..] => [*a, *b, *c, *d],
	}
}

/// The corner handles of a layer, if it is a rectangle big enough on screen to show them.
pub fn corner_handles(document: &DocumentMessageHandler, layer: LayerNodeIdentifier) -> Vec<CornerHandle> {
	let Some(node) = graph_modification_utils::get_rectangle_id(layer, &document.network_interface) else {
		return styled_corner_handles(document, layer);
	};
	let (Some(width), Some(height)) = (number(document, node, WidthInput::INDEX), number(document, node, HeightInput::INDEX)) else {
		return Vec::new();
	};
	let to_viewport = document.metadata().transform_to_viewport(layer);
	// Radii are measured as they will be once the layer's stretch is moved into its size (which grabbing a handle does)
	let stretch = rectangle_stretch(document, layer).max(DVec2::splat(1e-9));
	let scale_x = to_viewport.transform_vector2(DVec2::X).length() / stretch.x;
	let scale_y = to_viewport.transform_vector2(DVec2::Y).length() / stretch.y;
	let (width, height) = (width.abs() * stretch.x, height.abs() * stretch.y);
	if width * scale_x < MIN_SIDE_ON_SCREEN || height * scale_y < MIN_SIDE_ON_SCREEN {
		return Vec::new();
	}

	let radii = rectangle_radii(document, node);
	let half = DVec2::new(width, height) / 2.;
	let max_radius = half.x.min(half.y);
	// Clockwise from the top left, each with the direction toward the middle
	let corners = [DVec2::new(-1., -1.), DVec2::new(1., -1.), DVec2::new(1., 1.), DVec2::new(-1., 1.)];

	corners
		.iter()
		.enumerate()
		.filter_map(|(index, &sign)| {
			let corner_local = sign * half / stretch;
			let inward = -sign;
			let corner = to_viewport.transform_point2(corner_local);
			let along_x = to_viewport.transform_vector2(DVec2::new(inward.x, 0.)).try_normalize()?;
			let along_y = to_viewport.transform_vector2(DVec2::new(0., inward.y)).try_normalize()?;

			// On the corner's diagonal, at the radius (or a little inside an unrounded corner)
			let radius = radii[index].clamp(0., max_radius);
			let inset_x = (radius * scale_x).max(HANDLE_INSET);
			let inset_y = (radius * scale_y).max(HANDLE_INSET);
			let position = corner + along_x * inset_x + along_y * inset_y;

			Some(CornerHandle {
				layer,
				node,
				index,
				position,
				corner,
				along_x,
				along_y,
				scale_x,
				scale_y,
				max_radius,
				radii,
				styled: None,
			})
		})
		.collect()
}

/// The corner dots of any other shape (paths, booleans, polygons), which round its corners through a Corner Styles node
fn styled_corner_handles(document: &DocumentMessageHandler, layer: LayerNodeIdentifier) -> Vec<CornerHandle> {
	if document.network_interface.is_artboard(&layer.to_node(), &[]) {
		return Vec::new();
	}
	let Some(bounds) = document.metadata().bounding_box_viewport(layer) else { return Vec::new() };
	let size = bounds[1] - bounds[0];
	if size.x.min(size.y) < MIN_SIDE_ON_SCREEN {
		return Vec::new();
	}
	let spots = corner_spots(document, layer);
	// Detailed artwork would be buried under dots, so only simpler shapes show them (the Corner tool reaches every corner)
	if spots.len() > 24 {
		return Vec::new();
	}
	let to_viewport = document.metadata().document_to_viewport;
	let zoom = to_viewport.transform_vector2(DVec2::X).length().max(1e-9);
	let settings = layer_settings(document, layer);
	spots
		.into_iter()
		.map(|spot| {
			let (style, radius) = settings.get(spot.corner);
			let radius = if style == CornerStyle::Sharp { 0. } else { radius };
			let inward = to_viewport.transform_vector2(spot.inward).normalize_or_zero();
			CornerHandle {
				layer,
				node: NodeId(0),
				index: spot.corner,
				position: handle_position(document, &spot, radius),
				corner: to_viewport.transform_point2(spot.site),
				along_x: inward,
				along_y: inward,
				scale_x: zoom,
				scale_y: zoom,
				max_radius: f64::MAX,
				radii: [radius; 4],
				styled: Some((spot, zoom)),
			}
		})
		.collect()
}

/// The handle under the pointer among the selected rectangles' handles.
pub fn hovered_handle(document: &DocumentMessageHandler, pointer: DVec2) -> Option<CornerHandle> {
	let layers: Vec<LayerNodeIdentifier> = document.network_interface.selected_nodes().selected_visible_and_unlocked_layers(&document.network_interface).collect();
	if layers.len() > 8 {
		return None;
	}
	layers
		.into_iter()
		.flat_map(|layer| corner_handles(document, layer))
		.filter(|handle| handle.position.distance(pointer) <= GRAB_DISTANCE)
		.min_by(|a, b| a.position.distance(pointer).total_cmp(&b.position.distance(pointer)))
}

/// Draws the handles of the selected rectangles, highlighting the hovered or dragged one.
pub fn draw_handles(document: &DocumentMessageHandler, overlay_context: &mut OverlayContext, pointer: DVec2, active: Option<&CornerHandle>) {
	let layers: Vec<LayerNodeIdentifier> = document.network_interface.selected_nodes().selected_visible_and_unlocked_layers(&document.network_interface).collect();
	if layers.len() > 8 {
		return;
	}
	for layer in layers {
		for handle in corner_handles(document, layer) {
			let highlighted = active.is_some_and(|active| active.layer == handle.layer && active.index == handle.index) || handle.position.distance(pointer) <= GRAB_DISTANCE;
			let fill = if highlighted { COLOR_OVERLAY_BLUE } else { COLOR_OVERLAY_WHITE };
			overlay_context.circle(handle.position, 4., Some(fill), Some(COLOR_OVERLAY_BLUE));
		}
	}
}
