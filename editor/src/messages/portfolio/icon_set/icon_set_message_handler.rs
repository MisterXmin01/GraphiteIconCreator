use super::icon_set_message::{BoxField, BoxRow, RegenerateScope, ToolbarTab};
use super::utility_types::*;
use crate::messages::layout::utility_types::widget_prelude::*;
use crate::messages::portfolio::document::graph_operation::utility_types::{ModifyInputsContext, TransformIn};
use crate::messages::portfolio::document::node_graph::document_node_definitions::{ARTBOARD_DIMENSIONS_INPUT_INDEX, ARTBOARD_LOCATION_INPUT_INDEX, DefinitionIdentifier};
use crate::messages::portfolio::ingest::utility_types::TransferData;
use crate::messages::portfolio::document::utility_types::document_metadata::LayerNodeIdentifier;
use crate::messages::portfolio::document::utility_types::misc::{AlignAggregate, AlignAxis, FlipAxis, GroupFolderType};
use crate::messages::portfolio::document::utility_types::network_interface::{FlowType, InputConnector, NodeNetworkInterface, NodeTemplate, NodeTemplateImplementation};
use crate::messages::portfolio::utility_types::{PanelType, WorkspacePanelLayout};
use crate::messages::prelude::*;
use crate::node_graph_executor::NodeGraphExecutor;
use glam::{DAffine2, DVec2};
use graph_craft::document::value::TaggedValue;
use graph_craft::ProtoNodeIdentifier;
use graph_craft::document::{NodeId, NodeInput};
use graphene_std::{Color, NodeParameter};
use graphene_std::color::SRGBA8;
use graphene_std::vector::misc::BooleanOperation;
use graphene_std::vector::style::FillChoice;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

/// The artboard background input of the Artboard node.
const ARTBOARD_BACKGROUND_INPUT_INDEX: usize = 4;
/// The corner radius and "individual corners" inputs of the Rectangle node.
const RECTANGLE_CORNER_RADIUS_INPUT_INDEX: usize = 3;
const RECTANGLE_INDIVIDUAL_CORNERS_INPUT_INDEX: usize = 5;
/// The minimum time between rebuilds of the panels while the document keeps changing, such as during a drag.
const REFRESH_INTERVAL_MS: f64 = 120.;

#[derive(ExtractField)]
pub struct IconSetMessageContext<'a> {
	pub documents: &'a mut HashMap<DocumentId, DocumentMessageHandler>,
	pub active_document_id: Option<DocumentId>,
	pub executor: &'a mut NodeGraphExecutor,
	pub panel_layout: &'a WorkspacePanelLayout,
}

/// What a pending render is for.
#[derive(Debug, Clone)]
enum RenderPurpose {
	Code { artboard: u64 },
	Export { name: String, location: DVec2, size: DVec2, raster: Option<RasterKind> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RasterKind {
	Png,
	Webp,
}

#[derive(Debug, Default)]
struct ExportJob {
	remaining: usize,
	svgs: Vec<(String, String, DVec2, DVec2)>,
	files: Vec<(String, Vec<u8>)>,
	failures: Vec<String>,
	options: IconExportOptions,
	backdrops: Vec<(String, DVec2, DVec2)>,
}

/// A regeneration waiting for the user to confirm that hand-edited variants will be overwritten.
#[derive(Debug, Clone)]
struct PendingRegenerate {
	scope: RegenerateScope,
	edited: Vec<String>,
	total: usize,
}

#[derive(Debug, Clone)]
struct BoxEditorState {
	values: HashMap<BoxField, f64>,
	uniform: HashMap<BoxRow, bool>,
	increments: HashMap<BoxRow, f64>,
	/// The selection the values were read from, so they are reloaded when it changes.
	source: Vec<u64>,
	edited: bool,
}

impl Default for BoxEditorState {
	fn default() -> Self {
		Self {
			values: HashMap::new(),
			uniform: HashMap::from([(BoxRow::Size, true), (BoxRow::Scale, true), (BoxRow::Position, false), (BoxRow::Rotation, false), (BoxRow::Corners, true)]),
			increments: HashMap::from([(BoxRow::Size, 1.), (BoxRow::Scale, 10.), (BoxRow::Position, 1.), (BoxRow::Rotation, 15.), (BoxRow::Corners, 1.)]),
			source: Vec::new(),
			edited: false,
		}
	}
}

#[derive(Debug, Default, Clone)]
struct CodeState {
	artboard: Option<u64>,
	name: String,
	svg: String,
	rendering: bool,
	stale: bool,
}

#[derive(Debug, Default, ExtractField)]
pub struct IconSetMessageHandler {
	subscribed: bool,
	dirty: bool,
	last_refresh_ms: f64,
	toolbar_tab: ToolbarTab,
	checked: HashSet<u64>,
	pending_regenerate: Option<PendingRegenerate>,
	box_state: BoxEditorState,
	next_request: u64,
	requests: HashMap<u64, RenderPurpose>,
	code: CodeState,
	export_job: Option<ExportJob>,
	validation: Option<Vec<String>>,
	status: String,
}

// =====================
// Reading the icon set
// =====================

#[derive(Debug, Clone)]
struct ArtboardInfo {
	node: u64,
	name: String,
	location: DVec2,
	size: DVec2,
}

#[derive(Debug, Clone)]
struct VariantView {
	node: u64,
	id: String,
	size: f64,
	theme: String,
	record: Option<VariantRecord>,
	edited: bool,
}

#[derive(Debug, Clone)]
struct FamilyView {
	base: u64,
	id: String,
	variants: Vec<VariantView>,
}

fn artboard_value(interface: &NodeNetworkInterface, node: NodeId, index: usize) -> Option<DVec2> {
	match interface.document_network().nodes.get(&node)?.inputs.get(index)?.as_value()? {
		TaggedValue::DVec2(value) => Some(*value),
		_ => None,
	}
}

fn display_name(interface: &NodeNetworkInterface, node: NodeId) -> String {
	interface.node_metadata(&node, &[]).map(|node| node.persistent_metadata.display_name.clone()).unwrap_or_default()
}

fn artboards(document: &DocumentMessageHandler) -> Vec<ArtboardInfo> {
	let interface = &document.network_interface;
	let mut artboards: Vec<ArtboardInfo> = interface
		.all_artboards()
		.into_iter()
		.map(|layer| {
			let node = layer.to_node();
			ArtboardInfo {
				node: node.0,
				name: display_name(interface, node),
				location: artboard_value(interface, node, ARTBOARD_LOCATION_INPUT_INDEX).unwrap_or_default(),
				size: artboard_value(interface, node, ARTBOARD_DIMENSIONS_INPUT_INDEX).unwrap_or(DVec2::splat(24.)),
			}
		})
		.collect();
	artboards.sort_by(|a, b| (a.location.y, a.location.x).partial_cmp(&(b.location.y, b.location.x)).unwrap_or(std::cmp::Ordering::Equal));
	artboards
}

/// A hash of everything that makes up an artboard's artwork, ignoring where the artboard sits and its backdrop.
fn content_hash(interface: &NodeNetworkInterface, artboard: u64) -> u64 {
	let artboard = NodeId(artboard);
	let network = interface.document_network();
	let mut hasher = DefaultHasher::new();
	let mut nodes = vec![artboard];
	nodes.extend(interface.upstream_flow_back_from_nodes(vec![artboard], &[], FlowType::LayerChildrenUpstreamFlow));
	for id in nodes {
		let Some(node) = network.nodes.get(&id) else { continue };
		node.visible.hash(&mut hasher);
		for (index, input) in node.inputs.iter().enumerate() {
			if id == artboard && (index == ARTBOARD_LOCATION_INPUT_INDEX || index == ARTBOARD_BACKGROUND_INPUT_INDEX || index == 0) {
				continue;
			}
			format!("{input:?}").hash(&mut hasher);
		}
	}
	hasher.finish()
}

/// Groups the document's artboards into icon families using the recorded lineage, the layout order, and variant naming.
fn families(document: &DocumentMessageHandler, with_edit_state: bool) -> (Vec<FamilyView>, Vec<ArtboardInfo>) {
	let config = &document.icon_set;
	let interface = &document.network_interface;
	let all = artboards(document);
	let existing: HashSet<u64> = all.iter().map(|artboard| artboard.node).collect();
	let records: HashMap<u64, &VariantRecord> = config.lineage.iter().filter(|record| existing.contains(&record.variant) && existing.contains(&record.base)).map(|record| (record.variant, record)).collect();

	// Bases: the ordered ones first, then any other artboard that isn't a recorded variant or a name-matched variant of a base
	let mut bases: Vec<u64> = config.order.iter().copied().filter(|base| existing.contains(base) && !records.contains_key(base)).collect();
	let base_names: HashMap<String, u64> = all.iter().filter(|artboard| !records.contains_key(&artboard.node)).map(|artboard| (artboard.name.clone(), artboard.node)).collect();
	for artboard in &all {
		if bases.contains(&artboard.node) || records.contains_key(&artboard.node) {
			continue;
		}
		let named_variant = parse_variant_id(&artboard.name).is_some_and(|(base, _, _)| base_names.get(&base).is_some_and(|&base_node| base_node != artboard.node));
		if !named_variant {
			bases.push(artboard.node);
		}
	}

	let mut families: Vec<FamilyView> = bases
		.iter()
		.map(|&base| FamilyView {
			base,
			id: all.iter().find(|artboard| artboard.node == base).map(|artboard| artboard.name.clone()).unwrap_or_default(),
			variants: Vec::new(),
		})
		.collect();

	for artboard in &all {
		if bases.contains(&artboard.node) {
			continue;
		}
		let (base, size, theme, record) = if let Some(record) = records.get(&artboard.node) {
			(record.base, record.size, record.theme.clone(), Some((*record).clone()))
		} else if let Some((base_id, size, theme)) = parse_variant_id(&artboard.name) {
			let Some(&base) = base_names.get(&base_id) else { continue };
			(base, size, theme, None)
		} else {
			continue;
		};
		let Some(family) = families.iter_mut().find(|family| family.base == base) else { continue };
		let edited = with_edit_state && record.as_ref().and_then(|record| record.hash).is_some_and(|hash| hash != content_hash(interface, artboard.node));
		family.variants.push(VariantView {
			node: artboard.node,
			id: artboard.name.clone(),
			size,
			theme,
			record,
			edited,
		});
	}

	let themes = theme_order(config);
	for family in &mut families {
		family.variants.sort_by(|a, b| {
			let theme_a = themes.iter().position(|theme| theme == &a.theme).unwrap_or(usize::MAX);
			let theme_b = themes.iter().position(|theme| theme == &b.theme).unwrap_or(usize::MAX);
			(theme_a, -a.size).partial_cmp(&(theme_b, -b.size)).unwrap_or(std::cmp::Ordering::Equal)
		});
	}

	(families, all)
}

/// The families as the layout sees them: each base artboard's size and its variants by size and theme.
fn layout_families(families: &[FamilyView], all: &[ArtboardInfo]) -> Vec<Family> {
	families
		.iter()
		.map(|family| Family {
			base: family.base,
			size: all.iter().find(|info| info.node == family.base).map(|info| info.size).unwrap_or_default(),
			variants: family.variants.iter().map(|variant| (family_key(variant.size, &variant.theme), variant.node)).collect(),
		})
		.collect()
}

/// The artboard that holds a layer, if any.
fn containing_artboard(interface: &NodeNetworkInterface, layer: LayerNodeIdentifier) -> Option<LayerNodeIdentifier> {
	let metadata = interface.document_metadata();
	let mut current = Some(layer);
	while let Some(layer) = current {
		if layer == LayerNodeIdentifier::ROOT_PARENT {
			return None;
		}
		if interface.is_artboard(&layer.to_node(), &[]) {
			return Some(layer);
		}
		current = layer.parent(metadata);
	}
	None
}

fn selected_layers(document: &DocumentMessageHandler) -> Vec<LayerNodeIdentifier> {
	let interface = &document.network_interface;
	interface.selected_nodes().selected_layers(interface.document_metadata()).collect()
}

fn selected_non_artboard_layers(document: &DocumentMessageHandler) -> Vec<LayerNodeIdentifier> {
	let interface = &document.network_interface;
	selected_layers(document).into_iter().filter(|layer| !interface.is_artboard(&layer.to_node(), &[])).collect()
}

/// The artboards touched by the selection: selected artboards plus the artboards holding selected layers.
fn selected_artboards(document: &DocumentMessageHandler) -> Vec<u64> {
	let interface = &document.network_interface;
	let mut result = Vec::new();
	for layer in selected_layers(document) {
		if let Some(artboard) = containing_artboard(interface, layer)
			&& !result.contains(&artboard.to_node().0)
		{
			result.push(artboard.to_node().0);
		}
	}
	result
}

fn hex_color_input(hex: &str) -> FillChoice<SRGBA8> {
	FillChoice::Solid(SRGBA8::from_hex_str(hex).unwrap_or(SRGBA8::BLACK))
}

fn color_input_hex(input: &ColorInput) -> Option<String> {
	input.value.as_solid().map(|color| color.to_css_hex())
}

fn heading(text: &str) -> LayoutGroup {
	LayoutGroup::row(vec![TextLabel::new(text).bold(true).widget_instance()])
}

fn note(text: &str) -> LayoutGroup {
	LayoutGroup::row(vec![TextLabel::new(text).multiline(true).widget_instance()])
}

fn label(text: &str, width: u32) -> WidgetInstance {
	TextLabel::new(text).table_align(true).sizing(WidgetSizing::fixed(width)).widget_instance()
}

fn unrelated() -> WidgetInstance {
	Separator::new(SeparatorStyle::Unrelated).widget_instance()
}

fn related() -> WidgetInstance {
	Separator::new(SeparatorStyle::Related).widget_instance()
}

/// A widget callback that edits a copy of the configuration and sends it back.
fn edit_config<T>(config: &IconSetConfig, edit: impl Fn(&mut IconSetConfig, &T) + Send + Sync + 'static) -> impl Fn(&T) -> Message + Send + Sync + 'static {
	let config = config.clone();
	move |input: &T| {
		let mut config = config.clone();
		edit(&mut config, input);
		IconSetMessage::UpdateConfig { config: Box::new(config), label: None }.into()
	}
}

#[message_handler_data]
impl MessageHandler<IconSetMessage, IconSetMessageContext<'_>> for IconSetMessageHandler {
	fn process_message(&mut self, message: IconSetMessage, responses: &mut VecDeque<Message>, context: IconSetMessageContext) {
		let IconSetMessageContext {
			documents,
			active_document_id,
			executor,
			panel_layout,
		} = context;

		if !matches!(message, IconSetMessage::Tick) {
			self.dirty = true;
		}

		let Some(document_id) = active_document_id else {
			if matches!(message, IconSetMessage::Init) {
				self.subscribe(responses);
			}
			if matches!(message, IconSetMessage::Tick) && self.dirty {
				self.dirty = false;
				self.send_empty_layouts(panel_layout, responses);
			}
			return;
		};

		match message {
			IconSetMessage::Init => self.subscribe(responses),
			IconSetMessage::Tick => {
				let now = crate::messages::portfolio::sync::now_ms();
				if !self.dirty || now - self.last_refresh_ms < REFRESH_INTERVAL_MS {
					return;
				}
				self.dirty = false;
				self.last_refresh_ms = now;
				let Some(document) = documents.get_mut(&document_id) else { return };
				self.sync_order(document);
				self.refresh(document, executor, panel_layout, responses);
			}
			IconSetMessage::MarkDirty => {}

			// =======
			// Project
			// =======
			IconSetMessage::UpdateConfig { config, label } => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				let layout_changed = config.icons_per_row != document.icon_set.icons_per_row
					|| config.family_spacing != document.icon_set.family_spacing
					|| config.variant_gap != document.icon_set.variant_gap
					|| config.theme_gap != document.icon_set.theme_gap;
				document.icon_set = *config;
				if let Some(label) = label {
					responses.add(DocumentMessage::AddTransaction);
					responses.add(DocumentMessage::NameInteraction { action: label });
				}
				if layout_changed {
					self.reflow(document, true, responses);
				}
				responses.add(OverlaysMessage::Draw);
			}
			IconSetMessage::ApplyPreset { size } => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				// A NaN size keeps the icon size and only applies the chosen grid
				let preset = !size.is_nan();
				let config = &mut document.icon_set;
				if preset {
					config.base_size = size;
					config.grid_units = size as u32;
					config.target_sizes = [48., 32., 24., 16.].into_iter().filter(|&s| s < size).take(2).collect();
				}
				let spacing = config.base_size / config.grid_units.max(1) as f64;
				document.snapping_state.grid.rectangular_spacing = DVec2::splat(spacing);
				document.snapping_state.grid.origin = DVec2::ZERO;
				document.snapping_state.grid.origin_follows_artboard = true;
				document.snapping_state.grid_snapping = true;
				responses.add(DocumentMessage::GridVisibility { visible: true });
				let base = format_number(document.icon_set.base_size);
				self.status = format!("{base}×{base} icons on a {}-unit grid ({} px per unit)", document.icon_set.grid_units, format_number(spacing));
				if preset && artboards(document).is_empty() {
					self.new_icon(document, responses);
				}
			}

			// =====
			// Icons
			// =====
			IconSetMessage::NewIcon => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				self.new_icon(document, responses);
			}
			IconSetMessage::AdoptArtboards => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				let (families, _) = families(document, false);
				document.icon_set.order = families.iter().map(|family| family.base).collect();
				responses.add(DocumentMessage::AddTransaction);
				responses.add(DocumentMessage::NameInteraction { action: "Adopted Artboards as Icons".into() });
				for family in &families {
					let id = sanitize_id(&family.id);
					if id != family.id {
						responses.add(NodeGraphMessage::SetDisplayName {
							node_id: NodeId(family.base),
							network_path: Vec::new(),
							alias: id,
							skip_adding_history_step: true,
						});
					}
				}
				self.reflow(document, false, responses);
			}
			IconSetMessage::SelectArtboard { artboard, extend } => {
				let Some(document) = documents.get(&document_id) else { return };
				let mut nodes: Vec<NodeId> = if extend { selected_layers(document).iter().map(|layer| layer.to_node()).collect() } else { Vec::new() };
				nodes.push(NodeId(artboard));
				responses.add(NodeGraphMessage::SelectedNodesSet { nodes });
				if !extend && let Some(bounds) = document.metadata().bounding_box_document(LayerNodeIdentifier::new_unchecked(NodeId(artboard))) {
					let margin = (bounds[1] - bounds[0]) * 1.5;
					responses.add(NavigationMessage::FitViewportToBounds {
						bounds: [bounds[0] - margin, bounds[1] + margin],
						prevent_zoom_past_100: false,
					});
				}
			}
			IconSetMessage::RenameIcon { base, id } => {
				let Some(document) = documents.get(&document_id) else { return };
				let id = sanitize_id(&id);
				let (families, _) = families(document, false);
				let Some(family) = families.iter().find(|family| family.base == base) else { return };
				responses.add(DocumentMessage::AddTransaction);
				responses.add(DocumentMessage::NameInteraction {
					action: format!("Renamed Icon {} to {id}", family.id),
				});
				responses.add(NodeGraphMessage::SetDisplayName {
					node_id: NodeId(base),
					network_path: Vec::new(),
					alias: id.clone(),
					skip_adding_history_step: true,
				});
				// The variants follow the base ID
				for variant in &family.variants {
					responses.add(NodeGraphMessage::SetDisplayName {
						node_id: NodeId(variant.node),
						network_path: Vec::new(),
						alias: variant_id(&id, variant.size, &variant.theme),
						skip_adding_history_step: true,
					});
				}
			}
			IconSetMessage::ToggleChecked { artboard } => {
				if !self.checked.remove(&artboard) {
					self.checked.insert(artboard);
				}
			}
			IconSetMessage::CheckAll { checked } => {
				self.checked.clear();
				if checked && let Some(document) = documents.get(&document_id) {
					self.checked.extend(families(document, false).0.iter().map(|family| family.base));
				}
			}
			IconSetMessage::DeleteChecked => {
				let Some(document) = documents.get(&document_id) else { return };
				let (families, _) = families(document, false);
				let mut node_ids = Vec::new();
				for family in families.iter().filter(|family| self.checked.contains(&family.base)) {
					node_ids.push(NodeId(family.base));
					node_ids.extend(family.variants.iter().map(|variant| NodeId(variant.node)));
				}
				for family in &families {
					node_ids.extend(family.variants.iter().filter(|variant| self.checked.contains(&variant.node)).map(|variant| NodeId(variant.node)));
				}
				if node_ids.is_empty() {
					return;
				}
				responses.add(DocumentMessage::AddTransaction);
				responses.add(DocumentMessage::NameInteraction {
					action: format!("Deleted {} Icon Artboards", node_ids.len()),
				});
				responses.add(NodeGraphMessage::DeleteNodes { node_ids, delete_children: true });
				responses.add(IconSetMessage::ReflowWithinTransaction);
				self.checked.clear();
			}
			IconSetMessage::Reflow => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				self.reflow(document, true, responses);
			}
			IconSetMessage::ReflowWithinTransaction => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				self.reflow(document, false, responses);
			}

			// ========
			// Variants
			// ========
			IconSetMessage::GenerateMissing => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				self.generate_missing(document, responses);
			}
			IconSetMessage::RequestRegenerate { scope } => {
				let Some(document) = documents.get(&document_id) else { return };
				// Empty scopes from the toolbar menu mean the current selection (or the checked icons)
				let selection = selected_artboards(document);
				let scope = match scope {
					RegenerateScope::Families { bases } if bases.is_empty() => {
						let (families, _) = families(document, false);
						let mut bases: Vec<u64> = families.iter().filter(|family| self.checked.contains(&family.base)).map(|family| family.base).collect();
						if bases.is_empty() {
							bases = families
								.iter()
								.filter(|family| selection.contains(&family.base) || family.variants.iter().any(|variant| selection.contains(&variant.node)))
								.map(|family| family.base)
								.collect();
						}
						RegenerateScope::Families { bases }
					}
					RegenerateScope::Variants { variants } if variants.is_empty() => RegenerateScope::Variants {
						variants: selection.iter().copied().chain(self.checked.iter().copied()).collect(),
					},
					RegenerateScope::PropagateFrom { variant: 0 } => match selection.first() {
						Some(&variant) => RegenerateScope::PropagateFrom { variant },
						None => {
							self.status = "Select a variant to apply it to its related copies".into();
							return;
						}
					},
					scope => scope,
				};
				let targets = regeneration_targets(document, &scope);
				if targets.is_empty() {
					self.status = "Nothing to regenerate in this scope".into();
					return;
				}
				let edited: Vec<String> = targets.iter().filter(|target| target.edited).map(|target| target.id.clone()).collect();
				if edited.is_empty() {
					let Some(document) = documents.get_mut(&document_id) else { return };
					self.regenerate(document, &scope, responses);
				} else {
					self.pending_regenerate = Some(PendingRegenerate { scope, edited, total: targets.len() });
					responses.add(WorkspaceMessage::FocusPanel { panel_type: PanelType::IconList });
				}
			}
			IconSetMessage::ConfirmRegenerate => {
				let Some(pending) = self.pending_regenerate.take() else { return };
				let Some(document) = documents.get_mut(&document_id) else { return };
				self.regenerate(document, &pending.scope, responses);
			}
			IconSetMessage::CancelRegenerate => self.pending_regenerate = None,
			IconSetMessage::RecordHashes { variants } => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				for variant in variants {
					let hash = content_hash(&document.network_interface, variant);
					if let Some(record) = document.icon_set.lineage.iter_mut().rev().find(|record| record.variant == variant) {
						record.hash = Some(hash);
					}
				}
			}

			// ===========
			// Top toolbar
			// ===========
			IconSetMessage::SetToolbarTab { tab } => self.toolbar_tab = tab,

			// ==========
			// Box Editor
			// ==========
			IconSetMessage::SetBoxField { field, value } => {
				let Some(document) = documents.get(&document_id) else { return };
				self.set_box_field(document, field, value);
			}
			IconSetMessage::SetBoxUniform { row, uniform } => {
				self.box_state.uniform.insert(row, uniform);
			}
			IconSetMessage::SetBoxIncrement { row, increment } => {
				self.box_state.increments.insert(row, increment.abs().max(1e-6));
			}
			IconSetMessage::StepBoxField { field, direction } => {
				let Some(document) = documents.get(&document_id) else { return };
				let row = box_row(field);
				let increment = self.box_state.increments.get(&row).copied().unwrap_or(1.);
				let value = self.box_state.values.get(&field).copied().unwrap_or_default() + increment * direction;
				self.set_box_field(document, field, value);
			}
			IconSetMessage::ApplyBox => {
				let Some(document) = documents.get(&document_id) else { return };
				self.apply_box(document, responses);
			}
			IconSetMessage::ResetBox => {
				self.box_state.source.clear();
				self.box_state.edited = false;
			}
			IconSetMessage::ApplyCorners => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				self.apply_corners(document, responses);
			}

			// ============
			// Layout tools
			// ============
			IconSetMessage::Distribute { horizontal } => {
				let Some(document) = documents.get(&document_id) else { return };
				distribute(document, horizontal, responses);
			}
			IconSetMessage::MirrorSelected => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				insert_chain_node(document, graphene_std::graphic::mirror::IDENTIFIER, "Added Mirror Symmetry", responses);
			}
			IconSetMessage::RadialArraySelected => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				insert_chain_node(document, graphene_std::repeat_nodes::repeat_radial::IDENTIFIER, "Added Radial Array", responses);
			}

			// ================
			// Global variables
			// ================
			IconSetMessage::AddVariable { kind } => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				let count = document.icon_set.variables.iter().filter(|variable| variable.kind == kind).count() + 1;
				let name = match kind {
					VariableKind::FillColor => format!("fill-{count}"),
					VariableKind::StrokeColor => format!("stroke-color-{count}"),
					VariableKind::StrokeWidth => format!("stroke-{count}"),
					VariableKind::CornerRadius => format!("radius-{count}"),
				};
				document.icon_set.variables.push(GlobalVariable {
					name,
					kind,
					number: if kind == VariableKind::CornerRadius { 2. } else { 2. },
					color: "#ffffff".into(),
					bindings: Vec::new(),
				});
			}
			IconSetMessage::UpdateVariable { index, variable } => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				let value_changed = document.icon_set.variables.get(index).is_some_and(|old| old.number != variable.number || old.color != variable.color || old.kind != variable.kind);
				if let Some(slot) = document.icon_set.variables.get_mut(index) {
					*slot = variable;
				}
				if value_changed {
					apply_variable(document, index, responses);
				}
			}
			IconSetMessage::RemoveVariable { index } => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				if index < document.icon_set.variables.len() {
					document.icon_set.variables.remove(index);
				}
			}
			IconSetMessage::BindVariable { index } => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				let layers: Vec<u64> = selected_non_artboard_layers(document).iter().map(|layer| layer.to_node().0).collect();
				if let Some(variable) = document.icon_set.variables.get_mut(index) {
					for layer in layers {
						if !variable.bindings.contains(&layer) {
							variable.bindings.push(layer);
						}
					}
				}
				apply_variable(document, index, responses);
			}
			IconSetMessage::ApplyVariable { index } => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				apply_variable(document, index, responses);
			}
			IconSetMessage::ApplyAllVariables => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				for index in 0..document.icon_set.variables.len() {
					apply_variable(document, index, responses);
				}
			}

			// ======
			// Colors
			// ======
			IconSetMessage::ApplyColor { color, stroke } => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				let Some(color) = color_from_hex(&color) else { return };
				let layers = selected_non_artboard_layers(document);
				if layers.is_empty() {
					return;
				}
				responses.add(DocumentMessage::AddTransaction);
				responses.add(DocumentMessage::NameInteraction {
					action: format!("Set {} Color on {} Layers", if stroke { "Stroke" } else { "Fill" }, layers.len()),
				});
				for layer in layers {
					if stroke {
						set_stroke_color(&mut document.network_interface, layer, color, responses);
					} else {
						responses.add(GraphOperationMessage::FillColorSet { layer, color: Some(color) });
					}
				}
			}
			IconSetMessage::AddPaletteColor => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				let count = document.icon_set.palette.len() + 1;
				document.icon_set.palette.push(PaletteColor::new(&format!("Color {count}"), "#888888"));
			}
			IconSetMessage::ReplaceColorAcrossSet { from, to } => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				replace_color_across_set(document, &from, &to, responses);
			}

			// =============
			// Global layers
			// =============
			IconSetMessage::MakeSelectedLayersGlobal => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				make_layers_global(document, responses);
			}

			// =====================
			// Code, preview, export
			// =====================
			IconSetMessage::Rendered { request, svg, raster } => {
				let Some(purpose) = self.requests.remove(&request) else { return };
				match purpose {
					RenderPurpose::Code { artboard } => {
						self.code.rendering = false;
						if self.code.artboard == Some(artboard) {
							let size = documents
								.get(&document_id)
								.and_then(|document| artboards(document).into_iter().find(|info| info.node == artboard))
								.map(|info| info.size)
								.unwrap_or(DVec2::splat(24.));
							let options = documents.get(&document_id).map(|document| document.icon_set.export.clone()).unwrap_or_default();
							self.code.svg = svg.map(|svg| clean_svg(&svg, size, &options)).unwrap_or_default();
							responses.add(FrontendMessage::UpdateIconCode {
								name: self.code.name.clone(),
								svg: self.code.svg.clone(),
								size: size.x,
							});
						}
						if self.code.stale {
							self.code.stale = false;
							self.dirty = true;
						}
					}
					RenderPurpose::Export { name, location, size, raster: raster_kind } => {
						let Some(job) = self.export_job.as_mut() else { return };
						job.remaining = job.remaining.saturating_sub(1);
						match (raster_kind, svg, raster) {
							(None, Some(svg), _) => job.svgs.push((name, clean_svg(&svg, size, &job.options), location, size)),
							(Some(kind), _, Some((data, width, height))) => {
								let file_type = match kind {
									RasterKind::Png => crate::messages::frontend::utility_types::FileType::Png,
									RasterKind::Webp => crate::messages::frontend::utility_types::FileType::Webp,
								};
								match file_type.encode(width, height, data) {
									Ok(bytes) => job.files.push((format!("{name}.{}", file_type.extension()), bytes)),
									Err(error) => job.failures.push(format!("{name}: {error}")),
								}
							}
							_ => job.failures.push(name),
						}
						if job.remaining == 0
							&& let Some(job) = self.export_job.take()
						{
							let document_name = documents.get(&document_id).map(|document| document.name.clone()).unwrap_or_else(|| "icons".into());
							self.finish_export(job, &document_name, responses);
						}
					}
				}
			}
			IconSetMessage::CopyCode => {
				if !self.code.svg.is_empty() {
					responses.add(ClipboardMessage::Write {
						content: TransferData::Text(self.code.svg.clone()).into(),
					});
					self.status = format!("Copied the SVG of {}", self.code.name);
				}
			}
			IconSetMessage::Validate => {
				let Some(document) = documents.get(&document_id) else { return };
				self.validation = Some(validate(document));
				responses.add(WorkspaceMessage::FocusPanel { panel_type: PanelType::IconList });
			}
			IconSetMessage::Export => {
				let Some(document) = documents.get(&document_id) else { return };
				self.start_export(document, document_id, executor, responses);
			}
		}
	}

	advertise_actions!(IconSetMessageDiscriminant;);
}

fn box_row(field: BoxField) -> BoxRow {
	match field {
		BoxField::SizeX | BoxField::SizeY => BoxRow::Size,
		BoxField::ScaleX | BoxField::ScaleY => BoxRow::Scale,
		BoxField::PositionX | BoxField::PositionY => BoxRow::Position,
		BoxField::Rotation => BoxRow::Rotation,
		_ => BoxRow::Corners,
	}
}

/// One variant a regeneration rewrites (or creates).
#[derive(Debug, Clone)]
struct RegenerationTarget {
	id: String,
	base: u64,
	base_id: String,
	source: u64,
	source_size: f64,
	source_theme: String,
	size: f64,
	theme: String,
	existing: Option<u64>,
	edited: bool,
}

fn regeneration_targets(document: &DocumentMessageHandler, scope: &RegenerateScope) -> Vec<RegenerationTarget> {
	let config = &document.icon_set;
	let (families, _) = families(document, true);
	let mut targets = Vec::new();

	for family in &families {
		let in_scope_family = match scope {
			RegenerateScope::All => true,
			RegenerateScope::Families { bases } => bases.contains(&family.base),
			RegenerateScope::Variants { variants } => family.variants.iter().any(|variant| variants.contains(&variant.node)),
			RegenerateScope::PropagateFrom { variant } => family.variants.iter().any(|v| v.node == *variant),
		};
		if !in_scope_family {
			continue;
		}

		// The source is the base icon, unless propagating from a chosen variant
		let (source, source_size, source_theme) = match scope {
			RegenerateScope::PropagateFrom { variant } => {
				let Some(source) = family.variants.iter().find(|v| v.node == *variant) else { continue };
				(source.node, source.size, source.theme.clone())
			}
			_ => (family.base, config.base_size, config.base_theme.clone()),
		};

		for &size in &family_sizes(config) {
			for theme in theme_order(config) {
				if size_matches(size, config.base_size) && theme == config.base_theme {
					continue;
				}
				let existing = family.variants.iter().find(|variant| size_matches(variant.size, size) && variant.theme == theme);
				if let Some(existing) = existing {
					if existing.node == source {
						continue;
					}
					if let RegenerateScope::Variants { variants } = scope
						&& !variants.contains(&existing.node)
					{
						continue;
					}
				} else if matches!(scope, RegenerateScope::Variants { .. }) {
					continue;
				}
				targets.push(RegenerationTarget {
					id: variant_id(&family.id, size, &theme),
					base: family.base,
					base_id: family.id.clone(),
					source,
					source_size,
					source_theme: source_theme.clone(),
					size,
					theme: theme.clone(),
					existing: existing.map(|variant| variant.node),
					edited: existing.is_some_and(|variant| variant.edited),
				});
			}
		}
	}
	targets
}

impl IconSetMessageHandler {
	fn subscribe(&mut self, responses: &mut VecDeque<Message>) {
		if self.subscribed {
			return;
		}
		self.subscribed = true;
		responses.add(BroadcastMessage::SubscribeEvent {
			on: EventMessage::AnimationFrame,
			send: Box::new(IconSetMessage::Tick.into()),
		});
		responses.add(BroadcastMessage::SubscribeEvent {
			on: EventMessage::SelectionChanged,
			send: Box::new(IconSetMessage::MarkDirty.into()),
		});
		responses.add(BroadcastMessage::SubscribeEvent {
			on: EventMessage::GraphChanged,
			send: Box::new(IconSetMessage::MarkDirty.into()),
		});
	}

	/// Keeps the layout order in step with the artboards: new artboards that aren't variants join the end.
	fn sync_order(&mut self, document: &mut DocumentMessageHandler) {
		let (families, _) = families(document, false);
		let bases: Vec<u64> = families.iter().map(|family| family.base).collect();
		let mut order: Vec<u64> = document.icon_set.order.iter().copied().filter(|base| bases.contains(base)).collect();
		for base in bases {
			if !order.contains(&base) {
				order.push(base);
			}
		}
		document.icon_set.order = order;
	}

	fn new_icon(&mut self, document: &mut DocumentMessageHandler, responses: &mut VecDeque<Message>) {
		let config = document.icon_set.clone();
		let (families, _) = families(document, false);
		let mut number = families.len() + 1;
		let existing: HashSet<String> = families.iter().map(|family| family.id.clone()).collect();
		while existing.contains(&format!("icon-{number}")) {
			number += 1;
		}
		let id = NodeId::new();
		let backdrop = config.themes.iter().find(|theme| theme.name == config.base_theme).and_then(|theme| color_from_hex(&theme.backdrop)).unwrap_or(Color::WHITE);

		responses.add(DocumentMessage::AddTransaction);
		responses.add(DocumentMessage::NameInteraction { action: "Added an Icon".into() });

		// The first artboard would adopt the root's layers, so drop the white background an infinite canvas starts with
		if families.is_empty() {
			let interface = &document.network_interface;
			let backgrounds: Vec<NodeId> = LayerNodeIdentifier::ROOT_PARENT
				.children(interface.document_metadata())
				.map(|layer| layer.to_node())
				.filter(|node| display_name(interface, *node) == "Background" && interface.is_locked(node, &[]))
				.collect();
			if !backgrounds.is_empty() {
				responses.add(NodeGraphMessage::DeleteNodes {
					node_ids: backgrounds,
					delete_children: true,
				});
			}
		}

		responses.add(GraphOperationMessage::NewArtboard {
			id,
			location: DVec2::ZERO,
			dimensions: DVec2::splat(config.base_size),
			background: backdrop,
			clip: true,
		});
		responses.add(NodeGraphMessage::SetDisplayName {
			node_id: id,
			network_path: Vec::new(),
			alias: format!("icon-{number}"),
			skip_adding_history_step: true,
		});
		document.icon_set.order.push(id.0);
		responses.add(IconSetMessage::ReflowWithinTransaction);
		responses.add(NodeGraphMessage::SelectedNodesSet { nodes: vec![id] });
		self.status = format!("Added icon-{number}. Draw inside its artboard.");
	}

	fn reflow(&mut self, document: &mut DocumentMessageHandler, own_transaction: bool, responses: &mut VecDeque<Message>) {
		self.sync_order(document);
		let (families, all) = families(document, false);
		let config = &document.icon_set;
		let placements = compute_layout(config, &layout_families(&families, &all));

		let mut moved = 0;
		for placement in &placements {
			let Some(info) = all.iter().find(|info| info.node == placement.artboard) else { continue };
			let size = if placement.artboard == placement.artboard && families.iter().any(|family| family.base == placement.artboard) {
				info.size
			} else {
				DVec2::splat(placement.size)
			};
			if info.location.abs_diff_eq(placement.location, 1e-6) && info.size.abs_diff_eq(size, 1e-6) {
				continue;
			}
			if moved == 0 && own_transaction {
				responses.add(DocumentMessage::AddTransaction);
				responses.add(DocumentMessage::NameInteraction { action: "Reflowed the Icon Layout".into() });
			}
			moved += 1;
			responses.add(GraphOperationMessage::ResizeArtboard {
				layer: LayerNodeIdentifier::new_unchecked(NodeId(placement.artboard)),
				location: placement.location,
				dimensions: size,
			});
		}
		if moved > 0 {
			responses.add(NodeGraphMessage::RunDocumentGraph);
		}
	}

	fn generate_missing(&mut self, document: &mut DocumentMessageHandler, responses: &mut VecDeque<Message>) {
		let targets: Vec<RegenerationTarget> = regeneration_targets(document, &RegenerateScope::All).into_iter().filter(|target| target.existing.is_none()).collect();
		if targets.is_empty() {
			self.status = "Every icon already has all its variants".into();
			return;
		}
		responses.add(DocumentMessage::AddTransaction);
		responses.add(DocumentMessage::NameInteraction {
			action: format!("Generated {} Variants", targets.len()),
		});
		let mut created = Vec::new();
		for target in &targets {
			if let Some(new) = generate_variant(document, target, responses) {
				created.push(new);
			}
		}
		self.status = format!("Generated {} variants for {} icons", created.len(), targets.iter().map(|t| t.base).collect::<HashSet<_>>().len());
		responses.add(IconSetMessage::ReflowWithinTransaction);
		responses.add(IconSetMessage::RecordHashes { variants: created });
	}

	fn regenerate(&mut self, document: &mut DocumentMessageHandler, scope: &RegenerateScope, responses: &mut VecDeque<Message>) {
		let targets = regeneration_targets(document, scope);
		if targets.is_empty() {
			return;
		}
		responses.add(DocumentMessage::AddTransaction);
		responses.add(DocumentMessage::NameInteraction {
			action: format!("Regenerated {} Variants of {}", targets.len(), scope.describe()),
		});
		let old: Vec<NodeId> = targets.iter().filter_map(|target| target.existing).map(NodeId).collect();
		let mut created = Vec::new();
		for target in &targets {
			if let Some(new) = generate_variant(document, target, responses) {
				created.push(new);
			}
		}
		if !old.is_empty() {
			responses.add(NodeGraphMessage::DeleteNodes { node_ids: old, delete_children: true });
		}
		self.status = format!("Regenerated {} variants of {}", created.len(), scope.describe());
		responses.add(IconSetMessage::ReflowWithinTransaction);
		responses.add(IconSetMessage::RecordHashes { variants: created });
	}

	fn send_empty_layouts(&self, panel_layout: &WorkspacePanelLayout, responses: &mut VecDeque<Message>) {
		for (panel, target) in [
			(PanelType::IconList, LayoutTarget::IconListPanel),
			(PanelType::BoxEditor, LayoutTarget::BoxEditorPanel),
			(PanelType::Variables, LayoutTarget::VariablesPanel),
			(PanelType::Colors, LayoutTarget::ColorsPanel),
			(PanelType::SvgCode, LayoutTarget::SvgCodePanel),
		] {
			if panel_layout.is_panel_visible(panel) {
				responses.add(LayoutMessage::SendLayout {
					layout: Layout(vec![note("Open or create a document to work on an icon set.")]),
					layout_target: target,
				});
			}
		}
		responses.add(LayoutMessage::SendLayout {
			layout: self.toolbar_layout(None),
			layout_target: LayoutTarget::TopToolbar,
		});
	}

	fn refresh(&mut self, document: &mut DocumentMessageHandler, executor: &mut NodeGraphExecutor, panel_layout: &WorkspacePanelLayout, responses: &mut VecDeque<Message>) {
		responses.add(LayoutMessage::SendLayout {
			layout: self.toolbar_layout(Some(document)),
			layout_target: LayoutTarget::TopToolbar,
		});
		if panel_layout.focus_document {
			return;
		}
		if panel_layout.is_panel_visible(PanelType::IconList) {
			let layout = self.icon_list_layout(document);
			responses.add(LayoutMessage::SendLayout {
				layout,
				layout_target: LayoutTarget::IconListPanel,
			});
		}
		if panel_layout.is_panel_visible(PanelType::BoxEditor) {
			self.load_box_values(document);
			responses.add(LayoutMessage::SendLayout {
				layout: self.box_editor_layout(document),
				layout_target: LayoutTarget::BoxEditorPanel,
			});
		}
		if panel_layout.is_panel_visible(PanelType::Variables) {
			responses.add(LayoutMessage::SendLayout {
				layout: variables_layout(document),
				layout_target: LayoutTarget::VariablesPanel,
			});
		}
		if panel_layout.is_panel_visible(PanelType::Colors) {
			responses.add(LayoutMessage::SendLayout {
				layout: colors_layout(document),
				layout_target: LayoutTarget::ColorsPanel,
			});
		}
		if panel_layout.is_panel_visible(PanelType::SvgCode) {
			self.refresh_code(document, executor, responses);
		}
	}

	// ===============
	// Code inspector
	// ===============

	fn refresh_code(&mut self, document: &DocumentMessageHandler, executor: &mut NodeGraphExecutor, responses: &mut VecDeque<Message>) {
		let selected = selected_artboards(document);
		let artboard = selected.first().copied();
		let info = artboard.and_then(|artboard| artboards(document).into_iter().find(|info| info.node == artboard));

		let header = match &info {
			Some(info) => format!("{}  ·  {}×{}", info.name, format_number(info.size.x), format_number(info.size.y)),
			None => "Select an icon or a layer in one to see its SVG".into(),
		};
		let options = document.icon_set.export.clone();
		let decimals = options.round_decimals;
		responses.add(LayoutMessage::SendLayout {
			layout: Layout(vec![LayoutGroup::row(vec![
				TextLabel::new(header).bold(true).widget_instance(),
				unrelated(),
				TextButton::new("Copy")
					.icon("Copy")
					.tooltip_description("Copies this icon's cleaned SVG markup.")
					.disabled(info.is_none())
					.on_commit(|_| IconSetMessage::CopyCode.into())
					.widget_instance(),
				unrelated(),
				CheckboxInput::new(decimals.is_some())
					.tooltip_label("Round Coordinates")
					.tooltip_description("Rounds numbers in the output to the given number of decimal places.")
					.on_update(edit_config(&document.icon_set, |config, input: &CheckboxInput| {
						config.export.round_decimals = if input.checked { Some(2) } else { None };
					}))
					.widget_instance(),
				NumberInput::new(Some(decimals.unwrap_or(2) as f64))
					.int()
					.min(0.)
					.max(6.)
					.disabled(decimals.is_none())
					.tooltip_label("Decimal Places")
					.on_update(edit_config(&document.icon_set, |config, input: &NumberInput| {
						config.export.round_decimals = input.value.map(|value| value.max(0.) as u32);
					}))
					.widget_instance(),
				unrelated(),
				CheckboxInput::new(options.omit_dimensions)
					.tooltip_label("Omit Width and Height")
					.tooltip_description("Leaves out the root width and height, keeping only the viewBox, so the icon scales to its container.")
					.on_update(edit_config(&document.icon_set, |config, input: &CheckboxInput| config.export.omit_dimensions = input.checked))
					.widget_instance(),
				TextLabel::new("viewBox only").widget_instance(),
			])]),
			layout_target: LayoutTarget::SvgCodePanel,
		});

		let Some(info) = info else {
			if self.code.artboard.is_some() {
				self.code = CodeState::default();
				responses.add(FrontendMessage::UpdateIconCode {
					name: String::new(),
					svg: String::new(),
					size: 0.,
				});
			}
			return;
		};

		if self.code.rendering {
			self.code.stale = true;
			return;
		}
		self.code.artboard = Some(info.node);
		self.code.name = info.name.clone();
		let request = self.next_request();
		self.requests.insert(request, RenderPurpose::Code { artboard: info.node });
		self.code.rendering = true;
		if let Err(error) = executor.submit_icon_render(document, LayerNodeIdentifier::new_unchecked(NodeId(info.node)), info.size, None, request) {
			log::warn!("Could not render the icon's SVG: {error}");
			self.code.rendering = false;
			self.requests.remove(&request);
		}
		let _ = responses;
	}

	fn next_request(&mut self) -> u64 {
		self.next_request += 1;
		self.next_request
	}

	// ======
	// Export
	// ======

	fn start_export(&mut self, document: &DocumentMessageHandler, _document_id: DocumentId, executor: &mut NodeGraphExecutor, responses: &mut VecDeque<Message>) {
		let problems = validate(document);
		let blocking: Vec<&String> = problems.iter().filter(|problem| problem.starts_with("Duplicate")).collect();
		if !blocking.is_empty() {
			self.validation = Some(problems.clone());
			responses.add(DialogMessage::DisplayDialogError {
				title: "Fix the icon IDs before exporting".into(),
				description: blocking.iter().map(|problem| problem.as_str()).collect::<Vec<_>>().join("\n"),
			});
			return;
		}

		let config = &document.icon_set;
		let options = config.export.clone();
		let (families, all) = families(document, false);
		let mut items = Vec::new();
		for family in &families {
			let has_variants = !family.variants.is_empty();
			if let Some(info) = all.iter().find(|info| info.node == family.base) {
				let name = if has_variants && options.include_base_suffix {
					variant_id(&family.id, config.base_size, &config.base_theme)
				} else {
					family.id.clone()
				};
				items.push((info.clone(), name));
			}
			for variant in &family.variants {
				if let Some(info) = all.iter().find(|info| info.node == variant.node) {
					items.push((info.clone(), variant.id.clone()));
				}
			}
		}
		if items.is_empty() {
			self.status = "There are no icons to export".into();
			return;
		}

		let backdrops = theme_blocks(config, &layout_families(&families, &all))
			.into_iter()
			.filter_map(|(theme, location, size)| Some((config.themes.iter().find(|t| t.name == theme)?.backdrop.clone(), location, size)))
			.collect();
		let mut job = ExportJob {
			options: options.clone(),
			backdrops,
			..Default::default()
		};

		if options.strokes_to_fills {
			// Expanding strokes changes the document, so do it as its own undo step the user can revert after exporting
			responses.add(DocumentMessage::AddTransaction);
			responses.add(DocumentMessage::NameInteraction {
				action: "Converted Strokes to Fills for Export".into(),
			});
			let layers: Vec<NodeId> = items
				.iter()
				.flat_map(|(info, _)| LayerNodeIdentifier::new_unchecked(NodeId(info.node)).children(document.metadata()).map(|layer| layer.to_node()).collect::<Vec<_>>())
				.collect();
			responses.add(NodeGraphMessage::SelectedNodesSet { nodes: layers });
			responses.add(DocumentMessage::ExpandFillStrokeOnSelectedLayersNoTransaction);
			self.status = "Strokes were converted to fills. Export again to write the files (undo to restore the strokes).".into();
			let mut config = config.clone();
			config.export.strokes_to_fills = false;
			responses.add(IconSetMessage::UpdateConfig { config: Box::new(config), label: None });
			return;
		}

		for (info, name) in &items {
			let mut kinds: Vec<Option<RasterKind>> = vec![None];
			if options.png {
				kinds.push(Some(RasterKind::Png));
			}
			if options.webp {
				kinds.push(Some(RasterKind::Webp));
			}
			for raster in kinds {
				let request = self.next_request();
				self.requests.insert(
					request,
					RenderPurpose::Export {
						name: name.clone(),
						location: info.location,
						size: info.size,
						raster,
					},
				);
				let scale = raster.map(|_| options.raster_scale.max(0.1));
				match executor.submit_icon_render(document, LayerNodeIdentifier::new_unchecked(NodeId(info.node)), info.size, scale, request) {
					Ok(()) => job.remaining += 1,
					Err(error) => {
						self.requests.remove(&request);
						job.failures.push(format!("{name}: {error}"));
					}
				}
			}
		}

		self.status = format!("Exporting {} icons…", items.len());
		if job.remaining == 0 {
			self.finish_export(job, &document.name, responses);
		} else {
			self.export_job = Some(job);
		}
	}

	fn finish_export(&mut self, job: ExportJob, document_name: &str, responses: &mut VecDeque<Message>) {
		let mut files = job.files;
		let mut svgs = job.svgs;
		svgs.sort_by(|a, b| a.0.cmp(&b.0));
		match job.options.mode {
			CombinedExport::PerIcon => files.extend(svgs.iter().map(|(name, svg, _, _)| (format!("{name}.svg"), svg.clone().into_bytes()))),
			CombinedExport::Sprite => {
				let icons: Vec<(String, String, DVec2)> = svgs.iter().map(|(name, svg, _, size)| (name.clone(), svg.clone(), *size)).collect();
				files.push(("sprite.svg".into(), build_sprite(&icons).into_bytes()));
			}
			CombinedExport::Sheet => files.push(("sheet.svg".into(), build_sheet(&svgs, &job.backdrops).into_bytes())),
		}

		let base_name = sanitize_id(document_name.trim_end_matches(".graphite"));
		let (name, content) = if files.len() == 1 {
			let (name, content) = files.remove(0);
			(name, content)
		} else {
			match zip_files(&files) {
				Ok(bytes) => (format!("{base_name}-icons.zip"), bytes),
				Err(error) => {
					responses.add(DialogMessage::DisplayDialogError {
						title: "Unable to export the icon set".into(),
						description: error,
					});
					return;
				}
			}
		};
		let extension = name.rsplit('.').next().unwrap_or("svg").to_string();
		responses.add(FrontendMessage::TriggerSaveFile {
			name,
			folder: None,
			filters: vec![crate::messages::frontend::utility_types::FileFilter {
				name: format!("{} File", extension.to_uppercase()),
				mime_types: vec![if extension == "zip" { "application/zip".into() } else { "image/svg+xml".into() }],
				extensions: vec![extension],
			}],
			content: content.into(),
		});
		self.status = if job.failures.is_empty() {
			format!("Exported {} files", files.len().max(1))
		} else {
			format!("Exported with {} failures: {}", job.failures.len(), job.failures.join(", "))
		};
	}

	// ==========
	// Box Editor
	// ==========

	fn load_box_values(&mut self, document: &DocumentMessageHandler) {
		let layers = selected_non_artboard_layers(document);
		let source: Vec<u64> = layers.iter().map(|layer| layer.to_node().0).collect();
		if source == self.box_state.source && self.box_state.edited {
			return;
		}
		self.box_state.source = source;
		self.box_state.edited = false;
		self.box_state.values.clear();

		let metadata = document.metadata();
		let Some(bounds) = layers.iter().filter_map(|&layer| metadata.bounding_box_document(layer)).reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])]) else {
			return;
		};
		let origin = layers
			.first()
			.and_then(|&layer| containing_artboard(&document.network_interface, layer))
			.and_then(|artboard| artboard_value(&document.network_interface, artboard.to_node(), ARTBOARD_LOCATION_INPUT_INDEX))
			.unwrap_or_default();
		let size = bounds[1] - bounds[0];
		let values = &mut self.box_state.values;
		values.insert(BoxField::SizeX, size.x);
		values.insert(BoxField::SizeY, size.y);
		values.insert(BoxField::ScaleX, 100.);
		values.insert(BoxField::ScaleY, 100.);
		values.insert(BoxField::PositionX, bounds[0].x - origin.x);
		values.insert(BoxField::PositionY, bounds[0].y - origin.y);
		values.insert(BoxField::Rotation, 0.);

		if let Some(radii) = layers.first().and_then(|&layer| rectangle_radii(&document.network_interface, layer)) {
			values.insert(BoxField::CornerTopLeft, radii[0]);
			values.insert(BoxField::CornerTopRight, radii[1]);
			values.insert(BoxField::CornerBottomRight, radii[2]);
			values.insert(BoxField::CornerBottomLeft, radii[3]);
			values.insert(BoxField::CornerAll, radii[0]);
		}
	}

	fn set_box_field(&mut self, document: &DocumentMessageHandler, field: BoxField, value: f64) {
		if self.box_state.source.is_empty() {
			self.load_box_values(document);
		}
		let row = box_row(field);
		let uniform = self.box_state.uniform.get(&row).copied().unwrap_or(false);
		let values = &mut self.box_state.values;
		let old = values.get(&field).copied().unwrap_or_default();
		values.insert(field, value);
		if uniform {
			match field {
				BoxField::SizeX | BoxField::SizeY => {
					let other = if field == BoxField::SizeX { BoxField::SizeY } else { BoxField::SizeX };
					if old.abs() > 1e-9
						&& let Some(other_value) = values.get(&other).copied()
					{
						values.insert(other, other_value * value / old);
					}
				}
				BoxField::ScaleX => {
					values.insert(BoxField::ScaleY, value);
				}
				BoxField::ScaleY => {
					values.insert(BoxField::ScaleX, value);
				}
				BoxField::CornerAll => {
					for corner in [BoxField::CornerTopLeft, BoxField::CornerTopRight, BoxField::CornerBottomRight, BoxField::CornerBottomLeft] {
						values.insert(corner, value);
					}
				}
				_ => {}
			}
		}
		self.box_state.edited = true;
	}

	fn apply_box(&mut self, document: &DocumentMessageHandler, responses: &mut VecDeque<Message>) {
		let layers = selected_non_artboard_layers(document);
		let metadata = document.metadata();
		let Some(bounds) = layers.iter().filter_map(|&layer| metadata.bounding_box_document(layer)).reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])]) else {
			return;
		};
		let origin = layers
			.first()
			.and_then(|&layer| containing_artboard(&document.network_interface, layer))
			.and_then(|artboard| artboard_value(&document.network_interface, artboard.to_node(), ARTBOARD_LOCATION_INPUT_INDEX))
			.unwrap_or_default();
		let values = &self.box_state.values;
		let get = |field: BoxField, default: f64| values.get(&field).copied().unwrap_or(default);

		let old_size = (bounds[1] - bounds[0]).max(DVec2::splat(1e-9));
		let mut new_size = DVec2::new(get(BoxField::SizeX, old_size.x), get(BoxField::SizeY, old_size.y));
		new_size *= DVec2::new(get(BoxField::ScaleX, 100.), get(BoxField::ScaleY, 100.)) / 100.;
		let new_min = origin + DVec2::new(get(BoxField::PositionX, bounds[0].x - origin.x), get(BoxField::PositionY, bounds[0].y - origin.y));
		let rotation = get(BoxField::Rotation, 0.).to_radians();

		// Map the old bounds onto the new ones, then rotate around the new center
		let scale = DAffine2::from_translation(new_min) * DAffine2::from_scale(new_size / old_size) * DAffine2::from_translation(-bounds[0]);
		let center = new_min + new_size / 2.;
		let rotate = DAffine2::from_translation(center) * DAffine2::from_angle(rotation) * DAffine2::from_translation(-center);
		let document_transform = rotate * scale;
		if document_transform.abs_diff_eq(DAffine2::IDENTITY, 1e-9) {
			return;
		}
		let to_viewport = metadata.document_to_viewport;
		let viewport_transform = to_viewport * document_transform * to_viewport.inverse();

		responses.add(DocumentMessage::AddTransaction);
		responses.add(DocumentMessage::NameInteraction {
			action: format!("Box Edit of {} Layers", layers.len()),
		});
		for layer in layers {
			responses.add(GraphOperationMessage::TransformChange {
				layer,
				transform: viewport_transform,
				transform_in: TransformIn::Viewport,
				skip_rerender: false,
			});
		}
		self.box_state.source.clear();
		self.box_state.edited = false;
	}

	fn apply_corners(&mut self, document: &mut DocumentMessageHandler, responses: &mut VecDeque<Message>) {
		let values = &self.box_state.values;
		let radii = [BoxField::CornerTopLeft, BoxField::CornerTopRight, BoxField::CornerBottomRight, BoxField::CornerBottomLeft].map(|field| values.get(&field).copied().unwrap_or_default());
		let uniform = radii.iter().all(|&radius| (radius - radii[0]).abs() < 1e-9);
		let layers = selected_non_artboard_layers(document);
		if layers.is_empty() {
			return;
		}
		responses.add(DocumentMessage::AddTransaction);
		responses.add(DocumentMessage::NameInteraction {
			action: format!("Rounded Corners on {} Layers", layers.len()),
		});
		for layer in layers {
			set_corner_radii(document, layer, &radii, uniform, responses);
		}
	}

	// =======
	// Layouts
	// =======

	fn toolbar_layout(&self, document: Option<&DocumentMessageHandler>) -> Layout {
		let tabs = [
			(ToolbarTab::Draw, "Draw"),
			(ToolbarTab::Modify, "Modify"),
			(ToolbarTab::GridAlign, "Grid & Align"),
			(ToolbarTab::VariantsExport, "Variants & Export"),
		];
		let selected_index = tabs.iter().position(|(tab, _)| *tab == self.toolbar_tab).map(|index| index as u32);
		let entries = tabs
			.iter()
			.map(|&(tab, name)| RadioEntryData::new(name).label(name).on_update(move |_| IconSetMessage::SetToolbarTab { tab }.into()))
			.collect();
		let mut widgets = vec![RadioInput::new(entries).selected_index(selected_index).widget_instance(), unrelated(), unrelated()];

		let Some(document) = document else {
			widgets.push(TextLabel::new("Create or open a document to start an icon set").italic(true).widget_instance());
			return Layout(vec![LayoutGroup::row(widgets)]);
		};
		let selected = selected_non_artboard_layers(document).len();
		let config = &document.icon_set;

		match self.toolbar_tab {
			ToolbarTab::Draw => {
				widgets.extend([
					tool("GeneralSelectTool", "Select and Transform", || ToolMessage::ActivateToolSelect.into()),
					tool("VectorRectangleTool", "Rectangle", || ToolMessage::ActivateToolShapeRectangle.into()),
					tool("VectorEllipseTool", "Circle and Ellipse", || ToolMessage::ActivateToolShapeEllipse.into()),
					tool("VectorPolygonTool", "Polygon, Star and More Shapes", || ToolMessage::ActivateToolShape.into()),
					tool("VectorLineTool", "Line", || ToolMessage::ActivateToolShapeLine.into()),
					tool("VectorPenTool", "Pen and Polyline", || ToolMessage::ActivateToolPen.into()),
					tool("VectorSplineTool", "Spline", || ToolMessage::ActivateToolSpline.into()),
					tool("VectorFreehandTool", "Freehand", || ToolMessage::ActivateToolFreehand.into()),
					tool("VectorPathTool", "Edit Path Points", || ToolMessage::ActivateToolPath.into()),
					tool("VectorTextTool", "Text", || ToolMessage::ActivateToolText.into()),
					related(),
					tool("GeneralFillTool", "Fill", || ToolMessage::ActivateToolFill.into()),
					tool("GeneralEyedropperTool", "Eyedropper", || ToolMessage::ActivateToolEyedropper.into()),
					unrelated(),
					TextButton::new("New Icon").icon("Add").tooltip_description("Adds an artboard for a new base icon to the set.").on_commit(|_| IconSetMessage::NewIcon.into()).widget_instance(),
					unrelated(),
					CheckboxInput::new(config.keylines.visible)
						.icon("IconsGrid")
						.tooltip_label("Keylines")
						.tooltip_description("Shows the keyline guides (circle, square, tall and wide rectangles, diagonals) in every icon.")
						.on_update(edit_config(config, |config, input: &CheckboxInput| config.keylines.visible = input.checked))
						.widget_instance(),
				]);
			}
			ToolbarTab::Modify => {
				let none = selected == 0;
				let boolean = |operation: BooleanOperation, icon: &str, label: &str, description: &str| {
					action(icon, label, description, none, move || DocumentMessage::GroupSelectedLayers { group_folder_type: GroupFolderType::BooleanOperation(operation) }.into())
				};
				widgets.extend([
					boolean(BooleanOperation::Union, "BooleanUnion", "Live Union", "Merges the selected shapes. They stay editable until flattened."),
					boolean(BooleanOperation::SubtractFront, "BooleanSubtractFront", "Live Subtract", "Cuts the upper shapes out of the lowest one."),
					boolean(BooleanOperation::Intersect, "BooleanIntersect", "Live Intersect", "Keeps only where the shapes overlap."),
					boolean(BooleanOperation::Difference, "BooleanDifference", "Live Exclude", "Keeps the areas covered by an odd number of shapes."),
					action("NodePath", "Flatten", "Makes the result an editable path, ending the live operation.", none, move || NodeGraphMessage::AddPathNode.into()),
					unrelated(),
					action("ExpandFillStroke", "Stroke to Fill", "Converts the selected strokes into filled outlines.", none, move || DocumentMessage::ExpandFillStrokeOnSelectedLayers.into()),
					action("NodeRoundCorners", "Round Corners", "Applies the Box Editor's corner radii to the selected shapes.", none, move || IconSetMessage::ApplyCorners.into()),
					unrelated(),
					action("NodeMirror", "Mirror Symmetry", "Adds a live mirror copy of the selection.", none, move || IconSetMessage::MirrorSelected.into()),
					action("NodeRepeatRadial", "Radial Array", "Duplicates the selection around the center.", none, move || IconSetMessage::RadialArraySelected.into()),
					unrelated(),
					action("FlipHorizontal", "Flip Horizontal", "", none, move || DocumentMessage::FlipSelectedLayers { flip_axis: FlipAxis::X }.into()),
					action("FlipVertical", "Flip Vertical", "", none, move || DocumentMessage::FlipSelectedLayers { flip_axis: FlipAxis::Y }.into()),
					action("TurnNegative90", "Rotate 90° Counter-Clockwise", "", none, move || DocumentMessage::RotateSelectedLayers { degrees: -90. }.into()),
					action("TurnPositive90", "Rotate 90° Clockwise", "", none, move || DocumentMessage::RotateSelectedLayers { degrees: 90. }.into()),
					unrelated(),
					action("Link", "Make Global Layer", "Shares the selected layers with every icon in the set. Editing them then changes all icons.", none, move || IconSetMessage::MakeSelectedLayersGlobal.into()),
				]);
			}
			ToolbarTab::GridAlign => {
				let align = |icon: &str, label: &str, axis: AlignAxis, aggregate: AlignAggregate| action(icon, label, "", selected < 2, move || DocumentMessage::AlignSelectedLayers { axis, aggregate }.into());
				let grid_entries = vec![
					[8_u32, 12, 16, 24, 32, 48, 64]
						.into_iter()
						.map(|units| {
							MenuListEntry::new(format!("{units}"))
								.label(format!("{units} units per icon"))
								.on_update(edit_config(config, move |config, _: &()| config.grid_units = units))
						})
						.collect(),
				];
				let grid_index = [8_u32, 12, 16, 24, 32, 48, 64].iter().position(|&units| units == config.grid_units).map(|index| index as u32);
				widgets.extend([
					IconButton::new("Grid", 24)
						.tooltip_label("Show Grid")
						.on_update(|_| DocumentMessage::ToggleGridVisibility.into())
						.widget_instance(),
					IconButton::new("Snapping", 24).tooltip_label("Toggle Snapping").on_update(|_| DocumentMessage::ToggleSnapping.into()).widget_instance(),
					TextLabel::new("Grid").widget_instance(),
					DropdownInput::new(grid_entries)
						.selected_index(grid_index)
						.tooltip_label("Icon Grid")
						.tooltip_description("Divides each icon edge into this many grid units. Applying it sets the snapping grid.")
						.widget_instance(),
					TextButton::new("Apply Grid")
						.tooltip_description("Sets the snapping grid to the icon grid, measured from each artboard's corner.")
						.on_commit(|_| IconSetMessage::ApplyPreset { size: f64::NAN }.into())
						.widget_instance(),
					unrelated(),
					CheckboxInput::new(config.keylines.visible)
						.icon("IconsGrid")
						.tooltip_label("Keylines")
						.on_update(edit_config(config, |config, input: &CheckboxInput| config.keylines.visible = input.checked))
						.widget_instance(),
				]);
				let keyline = |name: &'static str, checked: bool, edit: fn(&mut KeylineSettings, bool)| {
					let checkbox_id = CheckboxId::new();
					[
						CheckboxInput::new(checked)
							.for_label(checkbox_id)
							.disabled(!config.keylines.visible)
							.on_update(edit_config(config, move |config, input: &CheckboxInput| edit(&mut config.keylines, input.checked)))
							.widget_instance(),
						TextLabel::new(name).for_checkbox(checkbox_id).disabled(!config.keylines.visible).widget_instance(),
					]
				};
				widgets.extend(keyline("Circle", config.keylines.circle, |k, v| k.circle = v));
				widgets.extend(keyline("Square", config.keylines.square, |k, v| k.square = v));
				widgets.extend(keyline("Tall", config.keylines.tall_rectangle, |k, v| k.tall_rectangle = v));
				widgets.extend(keyline("Wide", config.keylines.wide_rectangle, |k, v| k.wide_rectangle = v));
				widgets.extend(keyline("Diagonals", config.keylines.diagonals, |k, v| k.diagonals = v));
				widgets.extend([
					unrelated(),
					align("AlignLeft", "Align Left", AlignAxis::X, AlignAggregate::Min),
					align("AlignHorizontalCenter", "Align Horizontal Centers", AlignAxis::X, AlignAggregate::Center),
					align("AlignRight", "Align Right", AlignAxis::X, AlignAggregate::Max),
					align("AlignTop", "Align Top", AlignAxis::Y, AlignAggregate::Min),
					align("AlignVerticalCenter", "Align Vertical Centers", AlignAxis::Y, AlignAggregate::Center),
					align("AlignBottom", "Align Bottom", AlignAxis::Y, AlignAggregate::Max),
					related(),
					action("SwapHorizontal", "Distribute Horizontally", "Spaces the selected layers evenly from left to right.", selected < 3, move || IconSetMessage::Distribute { horizontal: true }.into()),
					action("SwapVertical", "Distribute Vertically", "Spaces the selected layers evenly from top to bottom.", selected < 3, move || IconSetMessage::Distribute { horizontal: false }.into()),
				]);
			}
			ToolbarTab::VariantsExport => {
				let sizes_text = config.target_sizes.iter().map(|&size| format_number(size)).collect::<Vec<_>>().join(", ");
				let mode_entries = vec![
					[(CombinedExport::PerIcon, "One SVG per icon"), (CombinedExport::Sprite, "SVG sprite (<symbol>)"), (CombinedExport::Sheet, "Laid-out SVG sheet")]
						.into_iter()
						.map(|(mode, name)| MenuListEntry::new(name).label(name).on_update(edit_config(config, move |config, _: &()| config.export.mode = mode)))
						.collect(),
				];
				let mode_index = [CombinedExport::PerIcon, CombinedExport::Sprite, CombinedExport::Sheet].iter().position(|&mode| mode == config.export.mode).map(|index| index as u32);
				let option = |name: &'static str, description: &'static str, checked: bool, edit: fn(&mut IconExportOptions, bool)| {
					let checkbox_id = CheckboxId::new();
					[
						CheckboxInput::new(checked)
							.for_label(checkbox_id)
							.tooltip_description(description)
							.on_update(edit_config(config, move |config, input: &CheckboxInput| edit(&mut config.export, input.checked)))
							.widget_instance(),
						TextLabel::new(name).for_checkbox(checkbox_id).tooltip_description(description).widget_instance(),
					]
				};
				widgets.extend([
					TextLabel::new("Base").widget_instance(),
					NumberInput::new(Some(config.base_size))
						.unit(" px")
						.min(1.)
						.tooltip_label("Base Icon Size")
						.on_update(edit_config(config, |config, input: &NumberInput| config.base_size = input.value.unwrap_or(64.).max(1.)))
						.widget_instance(),
					TextLabel::new("Sizes").widget_instance(),
					TextInput::new(sizes_text)
						.tooltip_label("Target Sizes")
						.tooltip_description("The sizes generated below each base icon, separated by commas, for example 32, 24.")
						.sizing(WidgetSizing::fixed(80))
						.on_update(edit_config(config, |config, input: &TextInput| {
							config.target_sizes = input.value.split([',', ' ', ';']).filter_map(|part| part.trim().trim_end_matches("px").parse::<f64>().ok()).filter(|&size| size > 0.).collect();
						}))
						.widget_instance(),
					TextLabel::new("Stroke").widget_instance(),
					NumberInput::new(Some(config.stroke_scaling * 100.))
						.unit("%")
						.min(0.)
						.max(100.)
						.tooltip_label("Stroke Scaling")
						.tooltip_description("How much strokes shrink with the geometry. 100% scales them proportionally; lower values keep smaller sizes bolder to preserve visual weight.")
						.on_update(edit_config(config, |config, input: &NumberInput| config.stroke_scaling = input.value.unwrap_or(60.).clamp(0., 100.) / 100.))
						.widget_instance(),
				]);
				let pixel_snap_id = CheckboxId::new();
				widgets.extend([
					CheckboxInput::new(config.pixel_snap)
						.for_label(pixel_snap_id)
						.tooltip_description("Rounds generated stroke weights to whole and half pixels so small sizes stay crisp.")
						.on_update(edit_config(config, |config, input: &CheckboxInput| config.pixel_snap = input.checked))
						.widget_instance(),
					TextLabel::new("Pixel snap").for_checkbox(pixel_snap_id).widget_instance(),
					unrelated(),
				]);
				widgets.extend([
					TextButton::new("Generate")
						.icon("Add")
						.emphasized(true)
						.tooltip_description("Generates every missing size and theme variant for the whole set from the base icons, as one undo step.")
						.on_commit(|_| IconSetMessage::GenerateMissing.into())
						.widget_instance(),
					TextButton::new("Regenerate")
						.icon("Reload")
						.tooltip_description("Reruns scaling and color transitions for the chosen scope.")
						.menu_list_children(vec![vec![
							MenuListEntry::new("all")
								.label("Entire icon set")
								.on_update(|_| IconSetMessage::RequestRegenerate { scope: RegenerateScope::All }.into()),
							MenuListEntry::new("families")
								.label("Selected icons and their variants")
								.on_update(|_| IconSetMessage::RequestRegenerate { scope: RegenerateScope::Families { bases: Vec::new() } }.into()),
							MenuListEntry::new("variants")
								.label("Selected variants")
								.on_update(|_| IconSetMessage::RequestRegenerate { scope: RegenerateScope::Variants { variants: Vec::new() } }.into()),
							MenuListEntry::new("propagate")
								.label("Apply selected variant to its related copies")
								.on_update(|_| IconSetMessage::RequestRegenerate { scope: RegenerateScope::PropagateFrom { variant: 0 } }.into()),
						]])
						.widget_instance(),
					IconButton::new("Reload", 24)
						.tooltip_label("Reflow Layout")
						.tooltip_description("Rearranges icons and variants into the configured layout.")
						.on_update(|_| IconSetMessage::Reflow.into())
						.widget_instance(),
					unrelated(),
					DropdownInput::new(mode_entries).selected_index(mode_index).tooltip_label("Export Format").widget_instance(),
				]);
				widgets.extend(option("Optimize", "Removes redundant markup from the output.", config.export.optimize, |e, v| e.optimize = v));
				widgets.extend(option("Strokes → fills", "Converts strokes to fills before exporting.", config.export.strokes_to_fills, |e, v| e.strokes_to_fills = v));
				widgets.extend(option("No width/height", "Keeps only the viewBox on each SVG.", config.export.omit_dimensions, |e, v| e.omit_dimensions = v));
				widgets.extend(option("PNG", "Also exports PNG previews.", config.export.png, |e, v| e.png = v));
				widgets.extend(option("WebP", "Also exports WebP previews.", config.export.webp, |e, v| e.webp = v));
				widgets.extend([
					TextButton::new("Check")
						.icon("Checkmark")
						.tooltip_description("Checks for duplicate IDs, missing variants, empty icons and naming conflicts.")
						.on_commit(|_| IconSetMessage::Validate.into())
						.widget_instance(),
					TextButton::new("Export")
						.icon("FileExport")
						.emphasized(true)
						.on_commit(|_| IconSetMessage::Export.into())
						.widget_instance(),
				]);
			}
		}

		Layout(vec![LayoutGroup::row(widgets)])
	}

	fn icon_list_layout(&self, document: &DocumentMessageHandler) -> Layout {
		let config = &document.icon_set;
		let (families, all) = families(document, true);
		let mut rows = Vec::new();

		rows.push(LayoutGroup::row(vec![
			TextButton::new("New Icon").icon("Add").on_commit(|_| IconSetMessage::NewIcon.into()).widget_instance(),
			TextButton::new("Generate")
				.tooltip_description("Generates every missing variant for the whole set.")
				.on_commit(|_| IconSetMessage::GenerateMissing.into())
				.widget_instance(),
			IconButton::new("Reload", 16)
				.tooltip_label("Reflow Layout")
				.tooltip_description("Puts every icon and variant back into the configured layout.")
				.on_update(|_| IconSetMessage::Reflow.into())
				.widget_instance(),
		]));

		rows.push(LayoutGroup::row(vec![
			label("Per row", 56),
			NumberInput::new(Some(config.icons_per_row as f64))
				.int()
				.min(1.)
				.tooltip_label("Icons Per Row")
				.tooltip_description("The most icon families in one row before the layout wraps. Families are never split.")
				.on_update(edit_config(config, |config, input: &NumberInput| config.icons_per_row = input.value.unwrap_or(8.).max(1.) as u32))
				.widget_instance(),
			label("Spacing", 56),
			NumberInput::new(Some(config.family_spacing))
				.unit(" px")
				.min(0.)
				.tooltip_label("Spacing Between Icons")
				.on_update(edit_config(config, |config, input: &NumberInput| config.family_spacing = input.value.unwrap_or(32.).max(0.)))
				.widget_instance(),
		]));

		// Where an edit lands
		rows.push(note(&scope_description(document, &families)));

		if !self.status.is_empty() {
			rows.push(LayoutGroup::row(vec![TextLabel::new(&self.status).italic(true).multiline(true).widget_instance()]));
		}

		if let Some(pending) = &self.pending_regenerate {
			rows.push(heading(&format!("Regenerate {} variants of {}?", pending.total, pending.scope.describe())));
			rows.push(note(&format!(
				"These were edited by hand and will be overwritten: {}. Variants outside this scope stay as they are, and you can undo this in one step.",
				pending.edited.join(", ")
			)));
			rows.push(LayoutGroup::row(vec![
				TextButton::new("Overwrite").emphasized(true).on_commit(|_| IconSetMessage::ConfirmRegenerate.into()).widget_instance(),
				TextButton::new("Cancel").on_commit(|_| IconSetMessage::CancelRegenerate.into()).widget_instance(),
			]));
		}

		if let Some(problems) = &self.validation {
			rows.push(heading("Pre-export check"));
			if problems.is_empty() {
				rows.push(note("✓ No problems found."));
			}
			for problem in problems {
				rows.push(note(&format!("⚠ {problem}")));
			}
		}

		let duplicates = duplicate_ids(all.iter().map(|artboard| artboard.name.as_str()));
		if families.is_empty() {
			rows.push(note("No icons yet. Use New Icon, or Adopt Artboards to turn existing artboards into icons."));
			rows.push(LayoutGroup::row(vec![TextButton::new("Adopt Artboards").on_commit(|_| IconSetMessage::AdoptArtboards.into()).widget_instance()]));
			return Layout(rows);
		}

		let selected = selected_artboards(document);
		rows.push(heading(&format!("Icons ({})", families.len())));
		for family in &families {
			let base = family.base;
			let is_selected = selected.contains(&base);
			let mut row = vec![
				CheckboxInput::new(self.checked.contains(&base))
					.tooltip_description("Checks this icon for batch actions.")
					.on_update(move |_| IconSetMessage::ToggleChecked { artboard: base }.into())
					.widget_instance(),
				TextInput::new(&family.id)
					.tooltip_label("Base ID")
					.tooltip_description("The icon's ID. Its variants are named after it, like id_32x32_dark.")
					.on_commit(|_| Message::NoOp)
					.on_update(move |input: &TextInput| IconSetMessage::RenameIcon { base, id: input.value.clone() }.into())
					.widget_instance(),
				IconButton::new(if is_selected { "FrameSelected" } else { "FrameAll" }, 16)
					.tooltip_label("Select and Show")
					.emphasized(is_selected)
					.on_update(move |_| IconSetMessage::SelectArtboard { artboard: base, extend: false }.into())
					.widget_instance(),
				IconButton::new("Reload", 16)
					.tooltip_label("Regenerate This Icon's Variants")
					.on_update(move |_| IconSetMessage::RequestRegenerate { scope: RegenerateScope::Families { bases: vec![base] } }.into())
					.widget_instance(),
			];
			if duplicates.contains(&family.id) {
				row.push(TextLabel::new("⚠ duplicate ID").tooltip_description("Another icon or variant has the same ID. Export uses IDs as file names.").widget_instance());
			}
			rows.push(LayoutGroup::row(row));

			for variant in &family.variants {
				let node = variant.node;
				let lineage = match &variant.record {
					Some(record) => format!("Generated from {} · {}", family.id, record.rules),
					None => "Named like a variant but not generated by the editor.".to_string(),
				};
				let mut badges = String::new();
				if variant.edited {
					badges.push_str(" ✎");
				}
				if duplicates.contains(&variant.id) {
					badges.push_str(" ⚠");
				}
				let is_selected = selected.contains(&node);
				let mut row = vec![
					TextLabel::new("").sizing(WidgetSizing::fixed(16)).widget_instance(),
					CheckboxInput::new(self.checked.contains(&node)).on_update(move |_| IconSetMessage::ToggleChecked { artboard: node }.into()).widget_instance(),
					TextButton::new(format!("{}{badges}", variant.id))
						.flush(true)
						.emphasized(is_selected)
						.tooltip_label(&variant.id)
						.tooltip_description(if variant.edited { format!("{lineage}\n✎ Edited by hand since it was generated.") } else { lineage })
						.on_commit(move |_| IconSetMessage::SelectArtboard { artboard: node, extend: false }.into())
						.widget_instance(),
					IconButton::new("Reload", 16)
						.tooltip_label("Regenerate This Variant")
						.on_update(move |_| IconSetMessage::RequestRegenerate { scope: RegenerateScope::Variants { variants: vec![node] } }.into())
						.widget_instance(),
					IconButton::new("Resync", 16)
						.tooltip_label("Apply to Related Copies")
						.tooltip_description("Uses this variant as the source and regenerates the icon's other variants from it.")
						.on_update(move |_| IconSetMessage::RequestRegenerate { scope: RegenerateScope::PropagateFrom { variant: node } }.into())
						.widget_instance(),
				];
				if variant.edited {
					row.push(TextLabel::new("edited").italic(true).widget_instance());
				}
				rows.push(LayoutGroup::row(row));
			}
		}

		let any_checked = !self.checked.is_empty();
		rows.push(LayoutGroup::row(vec![
			TextButton::new("Check All").on_commit(|_| IconSetMessage::CheckAll { checked: true }.into()).widget_instance(),
			TextButton::new("None").disabled(!any_checked).on_commit(|_| IconSetMessage::CheckAll { checked: false }.into()).widget_instance(),
			TextButton::new("Regenerate Checked")
				.disabled(!any_checked)
				.on_commit({
					let checked: Vec<u64> = self.checked.iter().copied().collect();
					move |_| IconSetMessage::RequestRegenerate { scope: RegenerateScope::Families { bases: checked.clone() } }.into()
				})
				.widget_instance(),
			TextButton::new("Delete Checked").disabled(!any_checked).on_commit(|_| IconSetMessage::DeleteChecked.into()).widget_instance(),
		]));

		if !config.global_layers.is_empty() {
			rows.push(heading("Global layers"));
			for global in &config.global_layers {
				rows.push(note(&format!("🌐 {} — shared by {} icons", global.name, global.instances.len())));
			}
		}

		Layout(rows)
	}

	fn box_editor_layout(&self, document: &DocumentMessageHandler) -> Layout {
		let layers = selected_non_artboard_layers(document);
		if layers.is_empty() {
			return Layout(vec![note("Select shapes to edit their size, scale, position, rotation and corners numerically.")]);
		}
		let state = &self.box_state;
		let value = |field: BoxField| state.values.get(&field).copied();
		let field = |field: BoxField, name: &str, unit: &str| {
			let increment = state.increments.get(&box_row(field)).copied().unwrap_or(1.);
			NumberInput::new(value(field))
				.label(name)
				.unit(unit)
				.step(increment)
				.increment_callback_increase(move |_| IconSetMessage::StepBoxField { field, direction: 1. }.into())
				.increment_callback_decrease(move |_| IconSetMessage::StepBoxField { field, direction: -1. }.into())
				.on_update(move |input: &NumberInput| IconSetMessage::SetBoxField { field, value: input.value.unwrap_or_default() }.into())
				.widget_instance()
		};
		let uniform = |row: BoxRow| {
			let checkbox_id = CheckboxId::new();
			[
				CheckboxInput::new(state.uniform.get(&row).copied().unwrap_or(false))
					.for_label(checkbox_id)
					.on_update(move |input: &CheckboxInput| IconSetMessage::SetBoxUniform { row, uniform: input.checked }.into())
					.widget_instance(),
				TextLabel::new("Uniform").for_checkbox(checkbox_id).widget_instance(),
			]
		};
		let increment = |row: BoxRow| {
			NumberInput::new(state.increments.get(&row).copied())
				.label("Increment")
				.min(0.)
				.tooltip_description("How much the arrows step this row's values.")
				.on_update(move |input: &NumberInput| IconSetMessage::SetBoxIncrement { row, increment: input.value.unwrap_or(1.) }.into())
				.widget_instance()
		};
		let section = |title: &str, row: BoxRow, fields: Vec<WidgetInstance>| {
			let mut first = vec![TextLabel::new(title).bold(true).widget_instance(), unrelated()];
			first.extend(uniform(row));
			first.push(unrelated());
			first.push(increment(row));
			vec![LayoutGroup::row(first), LayoutGroup::row(fields)]
		};

		let mut groups = vec![LayoutGroup::row(vec![
			TextButton::new("Apply")
				.emphasized(state.edited)
				.disabled(!state.edited)
				.on_commit(|_| IconSetMessage::ApplyBox.into())
				.widget_instance(),
			TextButton::new("Reset").on_commit(|_| IconSetMessage::ResetBox.into()).widget_instance(),
			unrelated(),
			TextLabel::new(format!("{} selected", layers.len())).italic(true).widget_instance(),
		])];
		groups.extend(section("Size", BoxRow::Size, vec![field(BoxField::SizeX, "W", " px"), field(BoxField::SizeY, "H", " px")]));
		groups.extend(section("Scale", BoxRow::Scale, vec![field(BoxField::ScaleX, "X", "%"), field(BoxField::ScaleY, "Y", "%")]));
		groups.extend(section("Position", BoxRow::Position, vec![field(BoxField::PositionX, "X", " px"), field(BoxField::PositionY, "Y", " px")]));
		groups.push(note("Position is measured from the icon's top-left corner."));
		groups.extend(section("Rotation", BoxRow::Rotation, vec![field(BoxField::Rotation, "Rotate by", "°")]));
		groups.extend(section(
			"Corners",
			BoxRow::Corners,
			vec![
				field(BoxField::CornerAll, "All", " px"),
				TextButton::new("Round")
					.icon("NodeRoundCorners")
					.tooltip_description("Applies these radii to the selected shapes. Rectangles get per-corner radii; other shapes are rounded at every corner.")
					.on_commit(|_| IconSetMessage::ApplyCorners.into())
					.widget_instance(),
			],
		));
		groups.push(LayoutGroup::row(vec![field(BoxField::CornerTopLeft, "↖", " px"), field(BoxField::CornerTopRight, "↗", " px")]));
		groups.push(LayoutGroup::row(vec![field(BoxField::CornerBottomLeft, "↙", " px"), field(BoxField::CornerBottomRight, "↘", " px")]));

		Layout(groups)
	}
}

fn tool(icon: &str, label: &str, message: impl Fn() -> Message + Send + Sync + 'static) -> WidgetInstance {
	IconButton::new(icon, 24).tooltip_label(label).on_update(move |_| message()).widget_instance()
}

fn action(icon: &str, label: &str, description: &str, disabled: bool, message: impl Fn() -> Message + Send + Sync + 'static) -> WidgetInstance {
	IconButton::new(icon, 24)
		.tooltip_label(label)
		.tooltip_description(description)
		.disabled(disabled)
		.on_update(move |_| message())
		.widget_instance()
}

fn scope_description(document: &DocumentMessageHandler, families: &[FamilyView]) -> String {
	let config = &document.icon_set;
	let layers = selected_non_artboard_layers(document);
	let global_instances: HashSet<u64> = config.global_layers.iter().flat_map(|global| global.instances.iter().copied()).collect();
	if layers.iter().any(|layer| global_instances.contains(&layer.to_node().0)) {
		return format!("Editing a 🌐 global layer: changes affect all {} icons.", families.len());
	}
	let artboards = selected_artboards(document);
	match artboards.as_slice() {
		[] => format!("Scope: whole set ({} icons). Select an icon to edit only it.", families.len()),
		[single] => {
			let name = families
				.iter()
				.find_map(|family| {
					if family.base == *single {
						Some(format!("base icon {}", family.id))
					} else {
						family.variants.iter().find(|v| v.node == *single).map(|v| format!("variant {}", v.id))
					}
				})
				.unwrap_or_else(|| "this artboard".into());
			format!("Scope: only {name}.")
		}
		many => format!("Scope: {} selected icons.", many.len()),
	}
}

/// Duplicates the target's source artboard, scales its content, adjusts strokes and colors, and names it. Returns the new artboard ID.
fn generate_variant(document: &mut DocumentMessageHandler, target: &RegenerationTarget, responses: &mut VecDeque<Message>) -> Option<u64> {
	let config = document.icon_set.clone();
	let interface = &document.network_interface;
	let source = NodeId(target.source);

	let mut copy_ids = HashMap::new();
	copy_ids.insert(source, NodeId(0));
	for (index, node_id) in interface.upstream_flow_back_from_nodes(vec![source], &[], FlowType::LayerChildrenUpstreamFlow).enumerate() {
		copy_ids.entry(node_id).or_insert(NodeId((index + 1) as u64));
	}
	let mut nodes: Vec<(NodeId, NodeTemplate)> = interface.copy_nodes(&copy_ids, &[]).collect();
	let new_ids: HashMap<NodeId, NodeId> = nodes.iter().map(|(id, _)| (*id, NodeId::new())).collect();
	let new_artboard = *new_ids.get(&NodeId(0))?;

	let scale = target.size / target.source_size;
	let from_theme = config.themes.iter().find(|theme| theme.name == target.source_theme).cloned().unwrap_or(ThemeRule {
		name: target.source_theme.clone(),
		..ThemeRule::bright()
	});
	let to_theme = config.themes.iter().find(|theme| theme.name == target.theme).cloned().unwrap_or(ThemeRule {
		name: target.theme.clone(),
		..ThemeRule::bright()
	});
	let backdrop = color_from_hex(&to_theme.backdrop);

	let mut stroke_count = 0;
	for (template_id, template) in nodes.iter_mut() {
		if *template_id == NodeId(0) {
			if let Some(input) = template.inputs.get_mut(ARTBOARD_DIMENSIONS_INPUT_INDEX) {
				*input = NodeInput::value(TaggedValue::DVec2(DVec2::splat(target.size)), false);
			}
			if let Some(backdrop) = backdrop
				&& let Some(input) = template.inputs.get_mut(ARTBOARD_BACKGROUND_INPUT_INDEX)
			{
				*input = NodeInput::value(TaggedValue::Color(backdrop), false);
			}
			continue;
		}
		let is_stroke = matches!(&template.implementation, NodeTemplateImplementation::ProtoNode(id) if *id == graphene_std::vector::stroke::IDENTIFIER);
		for (index, input) in template.inputs.iter_mut().enumerate() {
			let Some(mut value) = input.as_value_mut() else { continue };
			match &mut *value {
				TaggedValue::Color(color) => *color = transition_color(*color, &from_theme, &to_theme, &config.base_theme),
				TaggedValue::Number(weight) if is_stroke && index == graphene_std::vector::stroke::WeightInput::INDEX => {
					// A layer's scale doesn't scale its stroke, so the weight is the visible width in pixels
					let source_ratio = target.source_size / config.base_size;
					let target_ratio = target.size / config.base_size;
					// The weight this stroke would have in the base icon, undoing the source's own stroke rule
					let base_weight = if source_ratio > 0. { *weight / source_ratio.powf(config.stroke_scaling) } else { *weight };
					*weight = scaled_stroke_weight(base_weight, target_ratio, &config);
					stroke_count += 1;
				}
				_ => {}
			}
		}
	}

	let source_layer = LayerNodeIdentifier::new_unchecked(source);
	let children: Vec<NodeId> = source_layer.children(document.metadata()).map(|layer| layer.to_node()).collect();

	responses.add(NodeGraphMessage::AddNodes { nodes, new_ids: new_ids.clone() });
	responses.add(NodeGraphMessage::MoveLayerToStack {
		layer: LayerNodeIdentifier::new_unchecked(new_artboard),
		parent: LayerNodeIdentifier::ROOT_PARENT,
		insert_index: 0,
	});
	responses.add(NodeGraphMessage::SetDisplayName {
		node_id: new_artboard,
		network_path: Vec::new(),
		alias: target.id.clone(),
		skip_adding_history_step: true,
	});
	if (scale - 1.).abs() > 1e-9 {
		for child in children {
			let Some(&new_child) = copy_ids.get(&child).and_then(|copy| new_ids.get(copy)) else { continue };
			responses.add(GraphOperationMessage::TransformChange {
				layer: LayerNodeIdentifier::new_unchecked(new_child),
				transform: DAffine2::from_scale(DVec2::splat(scale)),
				transform_in: TransformIn::Local,
				skip_rerender: true,
			});
		}
	}

	let rules = format!(
		"{}×{} {} → {}×{} {} · geometry ×{} · strokes {}% scaling{}{} ({stroke_count} strokes)",
		format_number(target.source_size),
		format_number(target.source_size),
		target.source_theme,
		format_number(target.size),
		format_number(target.size),
		target.theme,
		format_number((scale * 1000.).round() / 1000.),
		format_number((config.stroke_scaling * 100.).round()),
		if config.pixel_snap { ", pixel-snapped" } else { "" },
		if target.source_theme != target.theme { format!(", colors {} → {}", target.source_theme, target.theme) } else { String::new() },
	);
	document.icon_set.lineage.push(VariantRecord {
		variant: new_artboard.0,
		base: target.base,
		size: target.size,
		theme: target.theme.clone(),
		rules,
		hash: None,
	});
	let _ = &target.base_id;
	Some(new_artboard.0)
}

fn validate(document: &DocumentMessageHandler) -> Vec<String> {
	let config = &document.icon_set;
	let (families, all) = families(document, false);
	let mut problems = Vec::new();

	for id in duplicate_ids(all.iter().map(|artboard| artboard.name.as_str())) {
		problems.push(format!("Duplicate ID \"{id}\" is used by more than one artboard"));
	}
	let mut file_names = HashSet::new();
	for artboard in &all {
		if artboard.name.trim().is_empty() {
			problems.push("An artboard has no ID".into());
		} else if sanitize_id(&artboard.name) != artboard.name {
			problems.push(format!("\"{}\" has characters that are unsafe in file names", artboard.name));
		}
		if !file_names.insert(artboard.name.to_lowercase()) && !artboard.name.is_empty() {
			problems.push(format!("\"{}\" collides with another file name when case is ignored", artboard.name));
		}
		if LayerNodeIdentifier::new_unchecked(NodeId(artboard.node)).children(document.metadata()).next().is_none() {
			problems.push(format!("\"{}\" is empty", artboard.name));
		}
	}
	for family in &families {
		for size in family_sizes(config) {
			for theme in theme_order(config) {
				if size_matches(size, config.base_size) && theme == config.base_theme {
					continue;
				}
				if !family.variants.iter().any(|variant| size_matches(variant.size, size) && variant.theme == theme) {
					problems.push(format!("\"{}\" is missing {}", family.id, variant_id(&family.id, size, &theme)));
				}
			}
		}
	}
	problems
}

fn distribute(document: &DocumentMessageHandler, horizontal: bool, responses: &mut VecDeque<Message>) {
	let metadata = document.metadata();
	let mut items: Vec<(LayerNodeIdentifier, [DVec2; 2])> = selected_non_artboard_layers(document)
		.into_iter()
		.filter_map(|layer| Some((layer, metadata.bounding_box_viewport(layer)?)))
		.collect();
	if items.len() < 3 {
		return;
	}
	let axis = if horizontal { DVec2::X } else { DVec2::Y };
	items.sort_by(|a, b| a.1[0].dot(axis).partial_cmp(&b.1[0].dot(axis)).unwrap_or(std::cmp::Ordering::Equal));
	let start = items.first().map(|item| item.1[0].dot(axis)).unwrap_or_default();
	let end = items.iter().map(|item| item.1[1].dot(axis)).fold(f64::MIN, f64::max);
	let total: f64 = items.iter().map(|item| (item.1[1] - item.1[0]).dot(axis)).sum();
	let gap = (end - start - total) / (items.len() - 1) as f64;

	responses.add(DocumentMessage::AddTransaction);
	responses.add(DocumentMessage::NameInteraction {
		action: format!("Distributed {} Layers {}", items.len(), if horizontal { "Horizontally" } else { "Vertically" }),
	});
	let mut cursor = start;
	for (layer, bounds) in items {
		let offset = cursor - bounds[0].dot(axis);
		if offset.abs() > 1e-9 {
			responses.add(GraphOperationMessage::TransformChange {
				layer,
				transform: DAffine2::from_translation(axis * offset),
				transform_in: TransformIn::Viewport,
				skip_rerender: false,
			});
		}
		cursor += (bounds[1] - bounds[0]).dot(axis) + gap;
	}
}

fn insert_chain_node(document: &mut DocumentMessageHandler, identifier: ProtoNodeIdentifier, action: &str, responses: &mut VecDeque<Message>) {
	let layers = selected_non_artboard_layers(document);
	if layers.is_empty() {
		return;
	}
	responses.add(DocumentMessage::AddTransaction);
	responses.add(DocumentMessage::NameInteraction { action: action.into() });
	for layer in layers {
		if let Some(mut modify) = ModifyInputsContext::new_with_layer(layer, &mut document.network_interface, responses) {
			modify.existing_proto_node_id(identifier.clone(), true);
		}
	}
	responses.add(NodeGraphMessage::RunDocumentGraph);
	responses.add(NodeGraphMessage::SendGraph);
}

/// The four corner radii of a layer's Rectangle node, clockwise from the top-left.
fn rectangle_radii(interface: &NodeNetworkInterface, layer: LayerNodeIdentifier) -> Option<[f64; 4]> {
	let node = rectangle_node(interface, layer)?;
	match interface.document_network().nodes.get(&node)?.inputs.get(RECTANGLE_CORNER_RADIUS_INPUT_INDEX)?.as_value()? {
		TaggedValue::BoxCorners(values) => Some(match values.as_slice() {
			[] => [0.; 4],
			[a] => [*a; 4],
			[a, b] => [*a, *b, *a, *b],
			[a, b, c] => [*a, *b, *c, *b],
			[a, b, c, d, ..] => [*a, *b, *c, *d],
		}),
		_ => None,
	}
}

fn rectangle_node(interface: &NodeNetworkInterface, layer: LayerNodeIdentifier) -> Option<NodeId> {
	let identifier = DefinitionIdentifier::ProtoNode(graphene_std::vector::generator_nodes::rectangle::IDENTIFIER);
	interface
		.upstream_flow_back_from_nodes(vec![layer.to_node()], &[], FlowType::HorizontalFlow)
		.find(|node| interface.reference(node, &[]).as_ref() == Some(&identifier))
}

fn set_corner_radii(document: &mut DocumentMessageHandler, layer: LayerNodeIdentifier, radii: &[f64; 4], uniform: bool, responses: &mut VecDeque<Message>) {
	let interface = &mut document.network_interface;
	if let Some(node_id) = rectangle_node(interface, layer) {
		let values = if uniform { vec![radii[0]] } else { radii.to_vec() };
		responses.add(NodeGraphMessage::SetInputValue {
			node_id,
			input_index: RECTANGLE_CORNER_RADIUS_INPUT_INDEX,
			value: Box::new(TaggedValue::BoxCorners(values)),
		});
		responses.add(NodeGraphMessage::SetInputValue {
			node_id,
			input_index: RECTANGLE_INDIVIDUAL_CORNERS_INPUT_INDEX,
			value: Box::new(TaggedValue::Bool(!uniform)),
		});
		return;
	}
	// Other shapes are rounded at every corner with a Round Corners node
	if let Some(mut modify) = ModifyInputsContext::new_with_layer(layer, interface, responses)
		&& let Some(node_id) = modify.existing_proto_node_id(graphene_std::vector::round_corners::IDENTIFIER, true)
	{
		responses.add(NodeGraphMessage::SetInputValue {
			node_id,
			input_index: 1,
			value: Box::new(TaggedValue::Number(radii[0])),
		});
	}
}

fn set_stroke_color(interface: &mut NodeNetworkInterface, layer: LayerNodeIdentifier, color: Color, responses: &mut VecDeque<Message>) {
	let Some(mut modify) = ModifyInputsContext::new_with_layer(layer, interface, responses) else { return };
	let Some(node_id) = modify.existing_proto_node_id(graphene_std::vector::stroke::IDENTIFIER, true) else { return };
	responses.add(NodeGraphMessage::SetInputValue {
		node_id,
		input_index: graphene_std::vector::stroke::PaintInput::INDEX,
		value: Box::new(TaggedValue::Color(color)),
	});
}

fn apply_variable(document: &mut DocumentMessageHandler, index: usize, responses: &mut VecDeque<Message>) {
	let Some(variable) = document.icon_set.variables.get(index).cloned() else { return };
	let existing: HashSet<u64> = document.metadata().all_layers().map(|layer| layer.to_node().0).collect();
	let layers: Vec<LayerNodeIdentifier> = variable.bindings.iter().filter(|layer| existing.contains(layer)).map(|&layer| LayerNodeIdentifier::new_unchecked(NodeId(layer))).collect();
	if layers.is_empty() {
		return;
	}
	responses.add(DocumentMessage::AddTransaction);
	responses.add(DocumentMessage::NameInteraction {
		action: format!("Updated Variable {} on {} Layers", variable.name, layers.len()),
	});
	for layer in layers {
		match variable.kind {
			VariableKind::FillColor => {
				if let Some(color) = color_from_hex(&variable.color) {
					responses.add(GraphOperationMessage::FillColorSet { layer, color: Some(color) });
				}
			}
			VariableKind::StrokeColor => {
				if let Some(color) = color_from_hex(&variable.color) {
					set_stroke_color(&mut document.network_interface, layer, color, responses);
				}
			}
			VariableKind::StrokeWidth => {
				if let Some(mut modify) = ModifyInputsContext::new_with_layer(layer, &mut document.network_interface, responses)
					&& let Some(node_id) = modify.existing_proto_node_id(graphene_std::vector::stroke::IDENTIFIER, false)
				{
					responses.add(NodeGraphMessage::SetInputValue {
						node_id,
						input_index: graphene_std::vector::stroke::WeightInput::INDEX,
						value: Box::new(TaggedValue::Number(variable.number)),
					});
				}
			}
			VariableKind::CornerRadius => set_corner_radii(document, layer, &[variable.number; 4], true, responses),
		}
	}
}

fn replace_color_across_set(document: &mut DocumentMessageHandler, from: &str, to: &str, responses: &mut VecDeque<Message>) {
	let (Some(from), Some(to)) = (color_from_hex(from), color_from_hex(to)) else { return };
	let from8 = SRGBA8::from(from);
	let mut changes = Vec::new();
	for artboard in document.network_interface.all_artboards() {
		for node_id in document.network_interface.upstream_flow_back_from_nodes(vec![artboard.to_node()], &[], FlowType::LayerChildrenUpstreamFlow) {
			let Some(node) = document.network_interface.document_network().nodes.get(&node_id) else { continue };
			for (input_index, input) in node.inputs.iter().enumerate() {
				if let Some(TaggedValue::Color(color)) = input.as_value()
					&& SRGBA8::from(*color) == from8
				{
					changes.push((node_id, input_index));
				}
			}
		}
	}
	if changes.is_empty() {
		return;
	}
	responses.add(DocumentMessage::AddTransaction);
	responses.add(DocumentMessage::NameInteraction {
		action: format!("Replaced a Color in {} Places Across the Set", changes.len()),
	});
	for (node_id, input_index) in changes {
		responses.add(NodeGraphMessage::SetInputValue {
			node_id,
			input_index,
			value: Box::new(TaggedValue::Color(to)),
		});
	}
}

/// Makes the selected layers global: their content is shared into a new layer at the bottom of every other icon,
/// so editing the shared content changes every icon at once.
fn make_layers_global(document: &mut DocumentMessageHandler, responses: &mut VecDeque<Message>) {
	let layers = selected_non_artboard_layers(document);
	if layers.is_empty() {
		return;
	}
	let interface = &document.network_interface;
	let all_artboards: Vec<LayerNodeIdentifier> = interface.all_artboards().into_iter().collect();

	responses.add(DocumentMessage::AddTransaction);
	responses.add(DocumentMessage::NameInteraction {
		action: format!("Made {} Layers Global", layers.len()),
	});

	for layer in layers {
		let Some(home_artboard) = containing_artboard(interface, layer) else { continue };
		let Some(source) = interface.document_network().nodes.get(&layer.to_node()).and_then(|node| node.inputs.get(1)).and_then(|input| input.as_node()) else {
			continue;
		};
		let home_size = artboard_value(interface, home_artboard.to_node(), ARTBOARD_DIMENSIONS_INPUT_INDEX).unwrap_or(DVec2::ONE);
		let name = display_name(interface, layer.to_node());
		let name = name.trim_start_matches(GLOBAL_LAYER_PREFIX).to_string();
		let name = if name.is_empty() { "Global".to_string() } else { name };

		let mut instances = vec![layer.to_node().0];
		responses.add(NodeGraphMessage::SetDisplayName {
			node_id: layer.to_node(),
			network_path: Vec::new(),
			alias: format!("{GLOBAL_LAYER_PREFIX}{name}"),
			skip_adding_history_step: true,
		});

		for artboard in &all_artboards {
			if *artboard == home_artboard {
				continue;
			}
			let size = artboard_value(interface, artboard.to_node(), ARTBOARD_DIMENSIONS_INPUT_INDEX).unwrap_or(home_size);
			let new_layer = NodeId::new();
			responses.add(GraphOperationMessage::NewCustomLayer {
				id: new_layer,
				nodes: Vec::new(),
				parent: *artboard,
				insert_index: usize::MAX,
			});
			responses.add(NodeGraphMessage::SetInput {
				input_connector: InputConnector::layer_secondary_input(new_layer),
				input: NodeInput::node(source, 0),
			});
			responses.add(NodeGraphMessage::SetDisplayName {
				node_id: new_layer,
				network_path: Vec::new(),
				alias: format!("{GLOBAL_LAYER_PREFIX}{name}"),
				skip_adding_history_step: true,
			});
			let scale = size.x / home_size.x.max(1e-9);
			if (scale - 1.).abs() > 1e-9 {
				responses.add(GraphOperationMessage::TransformSet {
					layer: LayerNodeIdentifier::new_unchecked(new_layer),
					transform: DAffine2::from_scale(DVec2::splat(scale)),
					transform_in: TransformIn::Local,
					skip_rerender: true,
				});
			}
			instances.push(new_layer.0);
		}
		document.icon_set.global_layers.push(GlobalLayer { name, source: source.0, instances });
	}
	responses.add(NodeGraphMessage::RunDocumentGraph);
}

fn variables_layout(document: &DocumentMessageHandler) -> Layout {
	let config = &document.icon_set;
	let selected = selected_non_artboard_layers(document).len();
	let mut rows = vec![
		note("Named values reused across the set. Bind a variable to the selected layers; changing its value updates every bound layer in one undo step."),
		LayoutGroup::row(
			VariableKind::ALL
				.iter()
				.map(|&kind| TextButton::new(format!("+ {}", kind.label())).on_commit(move |_| IconSetMessage::AddVariable { kind }.into()).widget_instance())
				.collect(),
		),
	];

	for (index, variable) in config.variables.iter().enumerate() {
		let update = {
			let variable = variable.clone();
			move |edit: fn(&mut GlobalVariable, f64, Option<String>), number: f64, text: Option<String>| {
				let mut variable = variable.clone();
				edit(&mut variable, number, text);
				IconSetMessage::UpdateVariable { index, variable }.into()
			}
		};
		let name_update = update.clone();
		let mut row = vec![
			TextInput::new(&variable.name)
				.sizing(WidgetSizing::fixed(110))
				.tooltip_label(variable.kind.label())
				.on_update(move |input: &TextInput| name_update(|v, _, text| v.name = text.unwrap_or_default(), 0., Some(input.value.clone())))
				.widget_instance(),
		];
		if variable.kind.is_color() {
			let color_update = update.clone();
			row.push(
				ColorInput::new(hex_color_input(&variable.color))
					.allow_none(false)
					.on_update(move |input: &ColorInput| color_update(|v, _, text| v.color = text.unwrap_or_default(), 0., color_input_hex(input)))
					.widget_instance(),
			);
		} else {
			let number_update = update.clone();
			row.push(
				NumberInput::new(Some(variable.number))
					.unit(" px")
					.min(0.)
					.step(0.5)
					.on_update(move |input: &NumberInput| number_update(|v, n, _| v.number = n, input.value.unwrap_or_default(), None))
					.widget_instance(),
			);
		}
		row.extend([
			TextButton::new(format!("Bind ({})", variable.bindings.len()))
				.disabled(selected == 0)
				.tooltip_description("Binds this variable to the selected layers and applies its value to them.")
				.on_commit(move |_| IconSetMessage::BindVariable { index }.into())
				.widget_instance(),
			IconButton::new("Reload", 16)
				.tooltip_label("Apply to Bound Layers")
				.on_update(move |_| IconSetMessage::ApplyVariable { index }.into())
				.widget_instance(),
			IconButton::new("Trash", 16).tooltip_label("Remove Variable").on_update(move |_| IconSetMessage::RemoveVariable { index }.into()).widget_instance(),
		]);
		rows.push(LayoutGroup::row(row));
	}
	if !config.variables.is_empty() {
		rows.push(LayoutGroup::row(vec![
			TextButton::new("Apply All").on_commit(|_| IconSetMessage::ApplyAllVariables.into()).widget_instance(),
		]));
	}
	Layout(rows)
}

fn colors_layout(document: &DocumentMessageHandler) -> Layout {
	let config = &document.icon_set;
	let selected = selected_non_artboard_layers(document).len();
	let mut rows = vec![heading("Palette")];

	for (index, swatch) in config.palette.iter().enumerate() {
		let color = swatch.color.clone();
		let stroke_color = swatch.color.clone();
		rows.push(LayoutGroup::row(vec![
			ColorInput::new(hex_color_input(&swatch.color))
				.allow_none(false)
				.on_update(edit_config(config, move |config, input: &ColorInput| {
					if let (Some(hex), Some(swatch)) = (color_input_hex(input), config.palette.get_mut(index)) {
						swatch.color = hex;
					}
				}))
				.widget_instance(),
			TextInput::new(&swatch.name)
				.sizing(WidgetSizing::fixed(90))
				.on_update(edit_config(config, move |config, input: &TextInput| {
					if let Some(swatch) = config.palette.get_mut(index) {
						swatch.name = input.value.clone();
					}
				}))
				.widget_instance(),
			TextButton::new("Fill")
				.disabled(selected == 0)
				.tooltip_description("Fills the selected layers with this color.")
				.on_commit(move |_| IconSetMessage::ApplyColor { color: color.clone(), stroke: false }.into())
				.widget_instance(),
			TextButton::new("Stroke")
				.disabled(selected == 0)
				.tooltip_description("Strokes the selected layers with this color.")
				.on_commit(move |_| IconSetMessage::ApplyColor { color: stroke_color.clone(), stroke: true }.into())
				.widget_instance(),
			IconButton::new("Trash", 16)
				.on_update(edit_config(config, move |config, _: &IconButton| {
					if index < config.palette.len() {
						config.palette.remove(index);
					}
				}))
				.widget_instance(),
		]));
	}
	rows.push(LayoutGroup::row(vec![TextButton::new("Add Color").icon("Add").on_commit(|_| IconSetMessage::AddPaletteColor.into()).widget_instance()]));

	// Replace one color everywhere in the set, using the first two swatches as a quick default
	if config.palette.len() >= 2 {
		rows.push(heading("Replace across the set"));
		let entries = |pick_from: bool| {
			vec![
				config
					.palette
					.iter()
					.enumerate()
					.map(|(index, swatch)| {
						let others: Vec<String> = config.palette.iter().map(|s| s.color.clone()).collect();
						let this = swatch.color.clone();
						MenuListEntry::new(format!("{index}")).label(format!("{} {}", swatch.name, swatch.color)).on_update(move |_| {
							let (from, to) = if pick_from { (this.clone(), others[0].clone()) } else { (others[0].clone(), this.clone()) };
							IconSetMessage::ReplaceColorAcrossSet { from, to }.into()
						})
					})
					.collect(),
			]
		};
		rows.push(LayoutGroup::row(vec![
			TextLabel::new("Replace").widget_instance(),
			DropdownInput::new(entries(true))
				.placeholder("color…")
				.tooltip_description("Replaces every use of the picked color with the first palette color.")
				.widget_instance(),
			TextLabel::new("with the first swatch, or the first swatch with").widget_instance(),
			DropdownInput::new(entries(false)).placeholder("color…").widget_instance(),
		]));
	}

	// Theme transitions
	rows.push(heading("Theme transitions"));
	rows.push(note(&format!(
		"Base icons are drawn in the \"{}\" theme. Each theme maps colors when variants are generated; unmatched colors are kept or have their lightness inverted.",
		config.base_theme
	)));
	for (theme_index, theme) in config.themes.iter().enumerate() {
		let modes = vec![
			[(UnmatchedColorMode::Keep, "Keep unmatched colors"), (UnmatchedColorMode::InvertLightness, "Invert unmatched lightness")]
				.into_iter()
				.map(|(mode, name)| {
					MenuListEntry::new(name).label(name).on_update(edit_config(config, move |config, _: &()| {
						if let Some(theme) = config.themes.get_mut(theme_index) {
							theme.unmatched = mode;
						}
					}))
				})
				.collect(),
		];
		rows.push(LayoutGroup::row(vec![
			TextLabel::new(&theme.name).bold(true).sizing(WidgetSizing::fixed(60)).widget_instance(),
			TextLabel::new("Backdrop").widget_instance(),
			ColorInput::new(hex_color_input(&theme.backdrop))
				.allow_none(false)
				.tooltip_description("The subtle background behind this theme's icons in the editor.")
				.on_update(edit_config(config, move |config, input: &ColorInput| {
					if let (Some(hex), Some(theme)) = (color_input_hex(input), config.themes.get_mut(theme_index)) {
						theme.backdrop = hex;
					}
				}))
				.widget_instance(),
			DropdownInput::new(modes).selected_index(Some(if theme.unmatched == UnmatchedColorMode::Keep { 0 } else { 1 })).widget_instance(),
		]));
		for (mapping_index, mapping) in theme.color_map.iter().enumerate() {
			let set = move |from: bool| {
				edit_config(config, move |config, input: &ColorInput| {
					if let (Some(hex), Some(mapping)) = (color_input_hex(input), config.themes.get_mut(theme_index).and_then(|theme| theme.color_map.get_mut(mapping_index))) {
						if from { mapping.from = hex } else { mapping.to = hex }
					}
				})
			};
			rows.push(LayoutGroup::row(vec![
				TextLabel::new("").sizing(WidgetSizing::fixed(60)).widget_instance(),
				ColorInput::new(hex_color_input(&mapping.from)).allow_none(false).on_update(set(true)).widget_instance(),
				TextLabel::new("→").widget_instance(),
				ColorInput::new(hex_color_input(&mapping.to)).allow_none(false).on_update(set(false)).widget_instance(),
				IconButton::new("Trash", 16)
					.on_update(edit_config(config, move |config, _: &IconButton| {
						if let Some(theme) = config.themes.get_mut(theme_index)
							&& mapping_index < theme.color_map.len()
						{
							theme.color_map.remove(mapping_index);
						}
					}))
					.widget_instance(),
			]));
		}
		rows.push(LayoutGroup::row(vec![
			TextLabel::new("").sizing(WidgetSizing::fixed(60)).widget_instance(),
			TextButton::new("Add Mapping")
				.icon("Add")
				.on_commit(edit_config(config, move |config, _: &()| {
					if let Some(theme) = config.themes.get_mut(theme_index) {
						theme.color_map.push(ColorMapping::new("#ffffff", "#000000"));
					}
				}))
				.widget_instance(),
		]));
	}
	Layout(rows)
}

/// Packs files into a zip archive in memory.
fn zip_files(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
	use std::io::Write;
	let mut buffer = std::io::Cursor::new(Vec::new());
	{
		let mut writer = zip::ZipWriter::new(&mut buffer);
		let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
		for (name, content) in files {
			writer.start_file(name.as_str(), options).map_err(|error| error.to_string())?;
			writer.write_all(content).map_err(|error| error.to_string())?;
		}
		writer.finish().map_err(|error| error.to_string())?;
	}
	Ok(buffer.into_inner())
}

/// Used by the overlays to draw the keylines in each icon.
pub fn keyline_icon_frames(document: &DocumentMessageHandler) -> Vec<(DVec2, DVec2)> {
	artboards(document).into_iter().map(|artboard| (artboard.location, artboard.size)).collect()
}

/// Used by the overlays to outline the theme blocks.
pub fn theme_block_frames(document: &DocumentMessageHandler) -> Vec<(String, DVec2, DVec2)> {
	let (families, _) = families(document, false);
	if families.len() < 1 || (document.icon_set.target_sizes.is_empty() && document.icon_set.themes.len() < 2) {
		return Vec::new();
	}
	let any_variants = families.iter().any(|family| !family.variants.is_empty());
	if !any_variants {
		return Vec::new();
	}
	let all = artboards(document);
	theme_blocks(&document.icon_set, &layout_families(&families, &all))
}
