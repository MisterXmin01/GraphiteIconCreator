//! Reading a layer's paths in document space and writing new paths back, for the tools that cut and rebuild geometry (Trim and Join).

use crate::messages::portfolio::document::graph_operation::utility_types::ModifyInputsContext;
use crate::messages::portfolio::document::utility_types::document_metadata::LayerNodeIdentifier;
use crate::messages::portfolio::document::utility_types::network_interface::InputConnector;
use crate::messages::prelude::*;
use glam::DAffine2;
use graph_craft::document::{NodeId, NodeInput};
use graph_craft::document::value::TaggedValue;
use graphene_std::list::List;
use graphene_std::vector::{Vector, VectorGeometry, VectorModification, VectorModificationType};
use kurbo::{Affine, BezPath, ParamCurve, PathSeg};

/// The layers whose paths can be cut and joined: visible, unlocked, holding vector geometry, and not artboards
pub fn path_layers(document: &DocumentMessageHandler) -> Vec<LayerNodeIdentifier> {
	let interface = &document.network_interface;
	document
		.metadata()
		.all_layers()
		.filter(|layer| {
			let node = layer.to_node();
			!interface.is_artboard(&node, &[]) && interface.is_visible(&node, &[]) && !interface.is_locked(&node, &[]) && document.metadata().layer_vector_data.contains_key(layer)
		})
		.filter(|layer| !layer.has_children(document.metadata()))
		.collect()
}

/// A layer's subpaths in document space
pub fn document_subpaths(document: &DocumentMessageHandler, layer: LayerNodeIdentifier) -> Vec<BezPath> {
	let Some(item) = document.metadata().layer_vector_data.get(&layer) else { return Vec::new() };
	let geometry = VectorGeometry::from_item(item);
	let affine = Affine::new(document.metadata().transform_to_document(layer).to_cols_array());
	geometry
		.stroke_bezpath_iter()
		.map(|mut bezpath| {
			bezpath.apply_affine(affine);
			bezpath
		})
		.collect()
}

pub fn subpath_segments(bezpath: &BezPath) -> (Vec<PathSeg>, bool) {
	let closed = matches!(bezpath.elements().last(), Some(kurbo::PathEl::ClosePath));
	(bezpath.segments().collect(), closed)
}

/// Joins segments that follow on from each other into a path
pub fn bezpath_from_segments(segments: &[PathSeg], closed: bool) -> Option<BezPath> {
	let first = segments.first()?;
	let mut bezpath = BezPath::new();
	bezpath.move_to(first.start());
	for segment in segments {
		bezpath.push(segment.as_path_el());
	}
	if closed {
		bezpath.close_path();
	}
	Some(bezpath)
}

/// Replaces everything a layer draws with these document-space paths, keeping its fill, stroke and other style nodes.
/// The layer's Path node (added if missing) removes what arrives from upstream and adds the new paths instead.
/// A layer left with no paths is deleted.
pub fn replace_layer_paths(document: &mut DocumentMessageHandler, layer: LayerNodeIdentifier, document_paths: &[BezPath], responses: &mut VecDeque<Message>) {
	if document_paths.is_empty() {
		responses.add(NodeGraphMessage::DeleteNodes {
			node_ids: vec![layer.to_node()],
			delete_children: true,
		});
		return;
	}

	// What reaches the Path node from upstream, all of which gets removed
	let interface = &document.network_interface;
	let upstream = match interface.layer_path_node(layer) {
		Some((path_node, _)) => document.metadata().vector_modify.get(&path_node).cloned(),
		None => document.metadata().layer_vector_data.get(&layer).map(|item| VectorGeometry::from_item(item)),
	};

	let to_local = document.metadata().transform_to_document(layer);
	let to_local = if to_local.matrix2.determinant().is_normal() { to_local.inverse() } else { DAffine2::IDENTITY };
	let affine = Affine::new(to_local.to_cols_array());
	let local_paths: Vec<BezPath> = document_paths
		.iter()
		.map(|bezpath| {
			let mut bezpath = bezpath.clone();
			bezpath.apply_affine(affine);
			bezpath
		})
		.collect();
	let (mut vector, mut paths) = (Vector::default(), List::new());
	vector.append_bezpaths(&mut paths, &local_paths);
	// Fresh IDs, since the ones counted up from 1 would be the same as the upstream ones removed below, cancelling the additions
	vector.vector_new_ids_from_hash(&mut paths, NodeId::new().0);

	let mut modification = VectorModification::create_from_vector(&vector, &paths);
	if let Some(upstream) = upstream {
		for id in upstream.segment_ids() {
			modification.modify(&VectorModificationType::RemoveSegment { id });
		}
		for index in 0..upstream.vector.point_count() as u32 {
			if let Some(id) = upstream.vector.point_id_at(index) {
				modification.modify(&VectorModificationType::RemovePoint { id });
			}
		}
	}

	let Some(mut modify) = ModifyInputsContext::new_with_layer(layer, &mut document.network_interface, responses) else { return };
	let Some(path_node) = modify.existing_proto_node_id(graphene_std::vector::path::IDENTIFIER, true) else { return };
	modify.set_input_with_refresh(InputConnector::node(path_node, graphene_std::vector::path::ModificationInput), NodeInput::value(TaggedValue::VectorModification(Box::new(modification)), false), true);
}

/// Chains paths whose ends meet (within `tolerance`) into continuous paths, closing each chain whose two ends meet.
/// Ends are matched nearest first, so a fan of lines meeting at one point joins in pairs rather than arbitrarily.
pub fn join_paths(paths: &[BezPath], tolerance: f64) -> Vec<BezPath> {
	let mut done: Vec<BezPath> = Vec::new();
	let mut open: Vec<Vec<PathSeg>> = Vec::new();
	for bezpath in paths {
		let (segments, closed) = subpath_segments(bezpath);
		if segments.is_empty() {
			continue;
		}
		if closed {
			done.push(bezpath.clone());
		} else {
			open.push(segments);
		}
	}

	let reverse = |chain: &[PathSeg]| -> Vec<PathSeg> { chain.iter().rev().map(|segment| segment.reverse()).collect() };
	let start = |chain: &[PathSeg]| chain.first().map(|segment| segment.start()).unwrap_or_default();
	let end = |chain: &[PathSeg]| chain.last().map(|segment| segment.end()).unwrap_or_default();

	while let Some(mut chain) = open.pop() {
		loop {
			// The nearest other end to either end of this chain
			let mut best: Option<(usize, bool, bool, f64)> = None;
			for (index, other) in open.iter().enumerate() {
				for (at_chain_end, chain_point) in [(true, end(&chain)), (false, start(&chain))] {
					for (other_start, other_point) in [(true, start(other)), (false, end(other))] {
						let distance = chain_point.distance(other_point);
						if distance <= tolerance && best.is_none_or(|(.., best_distance)| distance < best_distance) {
							best = Some((index, at_chain_end, other_start, distance));
						}
					}
				}
			}
			let Some((index, at_chain_end, other_start, _)) = best else { break };
			let other = open.swap_remove(index);
			chain = match (at_chain_end, other_start) {
				(true, true) => [chain, other].concat(),
				(true, false) => [chain, reverse(&other)].concat(),
				(false, false) => [other, chain].concat(),
				(false, true) => [reverse(&other), chain].concat(),
			};
		}
		let closed = chain.len() > 1 && start(&chain).distance(end(&chain)) <= tolerance;
		if closed {
			// Snap the last end onto the start so the closing doesn't add a sliver
			let first = start(&chain);
			if let Some(last) = chain.last_mut() {
				*last = move_end(*last, first);
			}
		}
		done.extend(bezpath_from_segments(&snap_joints(chain), closed));
	}
	done
}

/// Moves each segment's start onto the previous segment's end, closing the small gaps the joining tolerance allowed
fn snap_joints(mut chain: Vec<PathSeg>) -> Vec<PathSeg> {
	for index in 1..chain.len() {
		let previous_end = chain[index - 1].end();
		chain[index] = move_start(chain[index], previous_end);
	}
	chain
}

fn move_start(segment: PathSeg, point: kurbo::Point) -> PathSeg {
	match segment {
		PathSeg::Line(line) => PathSeg::Line(kurbo::Line::new(point, line.p1)),
		PathSeg::Quad(quad) => PathSeg::Quad(kurbo::QuadBez::new(point, quad.p1, quad.p2)),
		PathSeg::Cubic(cubic) => PathSeg::Cubic(kurbo::CubicBez::new(point, cubic.p1 + (point - cubic.p0), cubic.p2, cubic.p3)),
	}
}

fn move_end(segment: PathSeg, point: kurbo::Point) -> PathSeg {
	match segment {
		PathSeg::Line(line) => PathSeg::Line(kurbo::Line::new(line.p0, point)),
		PathSeg::Quad(quad) => PathSeg::Quad(kurbo::QuadBez::new(quad.p0, quad.p1, point)),
		PathSeg::Cubic(cubic) => PathSeg::Cubic(kurbo::CubicBez::new(cubic.p0, cubic.p1, cubic.p2 + (point - cubic.p3), point)),
	}
}

/// Joins the selected layers' paths into one continuous shape on the topmost selected layer, deleting the others
pub fn join_selected(document: &mut DocumentMessageHandler, responses: &mut VecDeque<Message>) {
	let interface = &document.network_interface;
	let selected: Vec<LayerNodeIdentifier> = interface
		.selected_nodes()
		.selected_visible_and_unlocked_layers(interface)
		.filter(|layer| !interface.is_artboard(&layer.to_node(), &[]) && document.metadata().layer_vector_data.contains_key(layer))
		.collect();
	let Some(&target) = selected.first() else { return };

	let paths: Vec<BezPath> = selected.iter().flat_map(|&layer| document_subpaths(document, layer)).collect();
	// A gap up to a fifth of a pixel on screen counts as meeting, at least a hundredth of a document unit
	let tolerance = (0.2 / document.document_ptz.zoom()).max(0.01);
	let joined = join_paths(&paths, tolerance);

	responses.add(DocumentMessage::AddTransaction);
	responses.add(DocumentMessage::NameInteraction { action: "Joined Paths".into() });
	replace_layer_paths(document, target, &joined, responses);
	let others: Vec<NodeId> = selected.iter().skip(1).map(|layer| layer.to_node()).collect();
	if !others.is_empty() {
		responses.add(NodeGraphMessage::DeleteNodes {
			node_ids: others,
			delete_children: true,
		});
	}
	responses.add(NodeGraphMessage::SelectedNodesSet { nodes: vec![target.to_node()] });
	responses.add(NodeGraphMessage::RunDocumentGraph);
}

#[cfg(test)]
mod tests {
	use super::join_paths;
	use kurbo::BezPath;

	fn line(a: (f64, f64), b: (f64, f64)) -> BezPath {
		let mut path = BezPath::new();
		path.move_to(a);
		path.line_to(b);
		path
	}

	#[test]
	fn four_lines_join_into_a_closed_square() {
		// Given in mixed order and directions
		let lines = [line((0., 0.), (10., 0.)), line((10., 10.), (0., 10.)), line((10., 10.), (10., 0.)), line((0., 0.), (0., 10.))];
		let joined = join_paths(&lines, 0.01);
		assert_eq!(joined.len(), 1);
		assert_eq!(joined[0].segments().count(), 4);
		assert!(matches!(joined[0].elements().last(), Some(kurbo::PathEl::ClosePath)));
	}

	#[test]
	fn distant_lines_stay_apart() {
		let joined = join_paths(&[line((0., 0.), (1., 0.)), line((5., 5.), (6., 5.))], 0.01);
		assert_eq!(joined.len(), 2);
	}
}
