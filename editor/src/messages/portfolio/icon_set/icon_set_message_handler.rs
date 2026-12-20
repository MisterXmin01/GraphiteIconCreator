use super::icon_set_message::{BoxField, BoxRow, PathOperation, RegenerateScope, ToolbarTab};
use super::utility_types::*;
use crate::messages::layout::utility_types::widget_prelude::*;
use crate::messages::portfolio::document::graph_operation::utility_types::{ModifyInputsContext, TransformIn};
use crate::messages::portfolio::document::node_graph::document_node_definitions::{ARTBOARD_DIMENSIONS_INPUT_INDEX, ARTBOARD_LOCATION_INPUT_INDEX, DefinitionIdentifier};
use crate::messages::portfolio::document::utility_types::document_metadata::LayerNodeIdentifier;
use crate::messages::portfolio::document::utility_types::misc::{AlignAggregate, AlignAxis, FlipAxis, GroupFolderType};
use crate::messages::portfolio::document::utility_types::network_interface::{FlowType, InputConnector, NodeNetworkInterface, NodeTemplate, NodeTemplateImplementation};
use crate::messages::portfolio::ingest::utility_types::TransferData;
use crate::messages::portfolio::utility_types::{PanelType, WorkspacePanelLayout};
use crate::messages::prelude::*;
use crate::messages::tool::common_functionality::graph_modification_utils;
use crate::node_graph_executor::NodeGraphExecutor;
use glam::{DAffine2, DVec2};
use graph_craft::ProtoNodeIdentifier;
use graph_craft::document::value::TaggedValue;
use graph_craft::document::{NodeId, NodeInput};
use graphene_std::color::SRGBA8;
use graphene_std::vector::misc::BooleanOperation;
use graphene_std::vector::style::FillChoice;
use graphene_std::{Color, NodeParameter};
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
	/// The folder each exported icon ID goes into, for icons in an Icon List folder
	folders: HashMap<String, String>,
}

impl ExportJob {
	/// The file path of an icon in the exported set: inside its folder, if it has one.
	fn path(&self, name: &str, extension: &str) -> String {
		match self.folders.get(name) {
			Some(folder) => format!("{}/{name}.{extension}", sanitize_folder(folder)),
			None => format!("{name}.{extension}"),
		}
	}
}

/// A folder name safe for a zip path, keeping `/` so nested folders stay nested.
fn sanitize_folder(folder: &str) -> String {
	folder
		.split('/')
		.map(|part| part.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' { c } else { '-' }).collect::<String>())
		.filter(|part| !part.trim().is_empty())
		.collect::<Vec<_>>()
		.join("/")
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
			uniform: HashMap::from([
				(BoxRow::Size, true),
				(BoxRow::Scale, true),
				(BoxRow::Position, false),
				(BoxRow::Rotation, false),
				(BoxRow::Corners, true),
			]),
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
	/// Base icons whose variants are shown in the Icon List
	expanded: HashSet<u64>,
	/// The named colors last handed to the color picker, so they are only resent when they change
	picker_swatches: Vec<crate::messages::layout::utility_types::widgets::input_widgets::ColorSwatch>,
	pending_regenerate: Option<PendingRegenerate>,
	box_state: BoxEditorState,
	next_request: u64,
	requests: HashMap<u64, RenderPurpose>,
	code: CodeState,
	export_job: Option<ExportJob>,
	validation: Option<Vec<String>>,
	status: String,
	/// A named color just picked in a color picker, waiting for its color to reach the selected shapes so they can be linked to it
	pending_link: Option<PendingLink>,
	/// The icon size whose guides are being edited, or the shared guides for `None`
	guide_size: Option<f64>,
	/// What the last command typed into the command line did, or why it couldn't run
	command_feedback: String,
	/// The document the guides are being drawn in, while it's open
	guide_drawing: Option<GuideDrawing>,
	/// The document the panels and toolbar were last built for
	active_document: Option<DocumentId>,
}

/// A guide set opened in its own document to be drawn with every tool
#[derive(Debug, Clone, Copy)]
struct GuideDrawing {
	/// The document the guides are drawn in
	document: DocumentId,
	/// The icon set document the guides belong to
	source: DocumentId,
	/// The icon size whose own guides are drawn, or the shared guides for `None`
	size: Option<f64>,
}

#[derive(Debug, Clone)]
struct PendingLink {
	swatch: crate::messages::layout::utility_types::widgets::input_widgets::ColorSwatch,
	color: Color,
	/// Each selected shape with its fill and stroke color from before the pick
	layers: Vec<(u64, Option<Color>, Option<Color>)>,
	picked_ms: f64,
}

/// How long after picking a named color its color may take to reach the shapes
const PENDING_LINK_MS: f64 = 4000.;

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

/// Reference images' artboards are named with this, which keeps them out of the icon set
pub const REFERENCE_PREFIX: &str = "Reference: ";

/// Whether this is a reference image's artboard, which is never treated as an icon
fn is_reference(interface: &NodeNetworkInterface, layer: LayerNodeIdentifier) -> bool {
	display_name(interface, layer.to_node()).starts_with(REFERENCE_PREFIX)
}

fn display_name(interface: &NodeNetworkInterface, node: NodeId) -> String {
	interface.node_metadata(&node, &[]).map(|node| node.persistent_metadata.display_name.clone()).unwrap_or_default()
}

fn artboards(document: &DocumentMessageHandler) -> Vec<ArtboardInfo> {
	let interface = &document.network_interface;
	let mut artboards: Vec<ArtboardInfo> = interface
		.all_artboards()
		.into_iter()
		.filter(|&layer| !is_reference(interface, layer))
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
	let records: HashMap<u64, &VariantRecord> = config
		.lineage
		.iter()
		.filter(|record| existing.contains(&record.variant) && existing.contains(&record.base))
		.map(|record| (record.variant, record))
		.collect();

	// Bases: the ordered ones first, then any other artboard that isn't a recorded variant or a name-matched variant of a base
	let mut bases: Vec<u64> = config.order.iter().copied().filter(|base| existing.contains(base) && !records.contains_key(base)).collect();
	let base_names: HashMap<String, u64> = all
		.iter()
		.filter(|artboard| !records.contains_key(&artboard.node))
		.map(|artboard| (artboard.name.clone(), artboard.node))
		.collect();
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
		IconSetMessage::UpdateConfig {
			config: Box::new(config),
			label: None,
		}
		.into()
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
		self.active_document = active_document_id;
		// A guide drawing document closed by hand ends the drawing
		if self.guide_drawing.is_some_and(|drawing| !documents.contains_key(&drawing.document)) {
			self.guide_drawing = None;
		}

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

		if self.pending_link.is_some()
			&& let Some(document) = documents.get_mut(&document_id)
		{
			self.resolve_pending_link(document);
		}

		match message {
			IconSetMessage::Init => self.subscribe(responses),
			IconSetMessage::SetGuideEditSize { size } => self.guide_size = size,
			IconSetMessage::RunCommand { text } => {
				match super::commands::run_command(&text, documents.get(&document_id)) {
					Ok(outcome) => {
						self.command_feedback = outcome.feedback;
						for message in outcome.messages {
							responses.add(message);
						}
					}
					Err(error) => self.command_feedback = error,
				}
				let document = documents.get(&document_id);
				responses.add(LayoutMessage::SendLayout {
					layout: self.toolbar_layout(document),
					layout_target: LayoutTarget::TopToolbar,
				});
			}
			IconSetMessage::SwatchPicked { swatch } => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				let Some(color) = color_from_hex(&swatch.color) else { return };
				let interface = &document.network_interface;
				let layers = graph_modification_utils::paintable_selected_layers(document)
					.into_iter()
					.map(|layer| {
						let fill = graph_modification_utils::get_fill_color(layer, interface);
						let stroke = graph_modification_utils::get_stroke_color(layer, interface).flatten();
						(layer.to_node().0, fill, stroke)
					})
					.collect();
				self.pending_link = Some(PendingLink {
					swatch,
					color,
					layers,
					picked_ms: crate::messages::portfolio::sync::now_ms(),
				});
			}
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
				let mut config = config;
				follow_palette_edits(document, &mut config.palette, responses);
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
			IconSetMessage::ImportSheet { name, svg } => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				self.import_sheet(document, name, &svg, responses);
			}
			IconSetMessage::SetSelectionFill { color } => {
				let Some(document) = documents.get(&document_id) else { return };
				responses.add(DocumentMessage::AddTransaction);
				let fill = color.map_or(FillChoice::None, FillChoice::Solid);
				graph_modification_utils::set_fill_for_selected_layers(fill, document, responses);
				responses.add(NodeGraphMessage::RunDocumentGraph);
			}
			IconSetMessage::SetSelectionStroke { color } => {
				let Some(document) = documents.get(&document_id) else { return };
				responses.add(DocumentMessage::AddTransaction);
				let width = common_stroke_width(document).flatten().unwrap_or(2.);
				graph_modification_utils::set_stroke_color_for_selected_layers(color, width, document, responses);
				responses.add(NodeGraphMessage::RunDocumentGraph);
			}
			IconSetMessage::SetSelectionStrokeWidth { width } => {
				let Some(document) = documents.get(&document_id) else { return };
				responses.add(DocumentMessage::AddTransaction);
				let width = width.max(0.);
				// Shapes without a stroke get one, in the shared stroke color or black
				let color = graph_modification_utils::selected_stroke_state(document).and_then(|state| state.optional_color).flatten().unwrap_or(Color::BLACK);
				for layer in graph_modification_utils::paintable_selected_layers(document) {
					if graph_modification_utils::get_stroke_width(layer, &document.network_interface).is_none() {
						let stroke = graphene_std::vector::style::Stroke::new(width);
						responses.add(GraphOperationMessage::StrokeSet { layer, color: Some(color), stroke });
					}
				}
				graph_modification_utils::set_stroke_weight_for_selected_layers(width, document, responses);
				responses.add(NodeGraphMessage::RunDocumentGraph);
			}
			IconSetMessage::JoinSelected => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				crate::messages::tool::common_functionality::path_geometry::join_selected(document, responses);
			}
			IconSetMessage::BakeRectangleScales { layers } => {
				let Some(document) = documents.get(&document_id) else { return };
				for layer in layers {
					crate::messages::tool::common_functionality::corner_radius_handles::bake_rectangle_scale(document, LayerNodeIdentifier::new_unchecked(NodeId(layer)), responses);
				}
			}
			IconSetMessage::ScaleStrokes { artboards, factor } => {
				let Some(document) = documents.get(&document_id) else { return };
				scale_strokes(document, &artboards, factor, responses);
			}
			IconSetMessage::AdoptArtboards => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				let (families, _) = families(document, false);
				document.icon_set.order = families.iter().map(|family| family.base).collect();
				responses.add(DocumentMessage::AddTransaction);
				responses.add(DocumentMessage::NameInteraction {
					action: "Adopted Artboards as Icons".into(),
				});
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
				let mut nodes: Vec<NodeId> = if extend {
					selected_layers(document).iter().map(|layer| layer.to_node()).collect()
				} else {
					Vec::new()
				};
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
			IconSetMessage::ToggleExpanded { base } => {
				if !self.expanded.remove(&base) {
					self.expanded.insert(base);
				}
			}
			IconSetMessage::ExpandAll { expanded } => {
				self.expanded.clear();
				if expanded && let Some(document) = documents.get(&document_id) {
					self.expanded.extend(families(document, false).0.iter().map(|family| family.base));
				}
				if let Some(document) = documents.get_mut(&document_id) {
					document.icon_set.folders.iter_mut().for_each(|folder| folder.collapsed = !expanded);
				}
			}
			IconSetMessage::NewFolder => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				let bases = self.batch_bases(document);
				let mut number = document.icon_set.folders.len() + 1;
				while document.icon_set.folders.iter().any(|folder| folder.name == format!("Folder {number}")) {
					number += 1;
				}
				document.icon_set.folders.push(IconFolder {
					name: format!("Folder {number}"),
					..Default::default()
				});
				let index = document.icon_set.folders.len() - 1;
				document.icon_set.move_to_folder(&bases, Some(index));
				self.status = format!("Added Folder {number} with {} icons. Check icons and use the folder's Move Here button to add more.", bases.len());
				self.reflow(document, true, responses);
			}
			IconSetMessage::RenameFolder { index, name } => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				let name = name.trim().to_string();
				if let Some(folder) = document.icon_set.folders.get_mut(index)
					&& !name.is_empty()
				{
					folder.name = name;
				}
			}
			IconSetMessage::DeleteFolder { index } => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				if index < document.icon_set.folders.len() {
					let folder = document.icon_set.folders.remove(index);
					self.status = format!("Removed the folder {}. Its {} icons are kept.", folder.name, folder.icons.len());
				}
			}
			IconSetMessage::ToggleFolder { index } => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				if let Some(folder) = document.icon_set.folders.get_mut(index) {
					folder.collapsed = !folder.collapsed;
				}
			}
			IconSetMessage::MoveToFolder { index } => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				let bases = self.batch_bases(document);
				if bases.is_empty() {
					self.status = "Check the icons to move first (or select them on the canvas)".into();
					return;
				}
				document.icon_set.move_to_folder(&bases, index);
				self.reflow(document, true, responses);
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
			IconSetMessage::DrawGuides => {
				let Some(document) = documents.get(&document_id) else { return };
				let config = &document.icon_set;
				// The set being edited is drawn (a size without its own set draws the shared one), at its icon size
				let own_size = self.guide_size.filter(|&size| config.guides.own(size).is_some());
				let size = own_size.unwrap_or(config.base_size).max(1.);
				let shapes = match own_size {
					Some(size) => config.guides.own(size).map(|own| own.shapes.clone()).unwrap_or_default(),
					None => config.guides.shared.clone(),
				};
				let svg = guide_drawing_svg(&shapes, size);
				let drawing = DocumentId(crate::application::generate_uuid());
				let name = match own_size {
					Some(size) => format!("Guides {} px", format_number(size)),
					None => "Guides (Shared)".to_string(),
				};
				self.guide_drawing = Some(GuideDrawing {
					document: drawing,
					source: document_id,
					size: own_size,
				});
				self.toolbar_tab = ToolbarTab::Guides;
				responses.add(PortfolioMessage::NewDocumentWithId { name, document_id: drawing });
				responses.add(IconSetMessage::SetUpGuideDrawing { size, svg });
			}
			IconSetMessage::SetUpGuideDrawing { size, svg } => {
				let Some(drawing) = self.guide_drawing.filter(|drawing| drawing.document == document_id) else { return };
				// The drawing document gets the icon size and grid, so its grid, keylines and snapping match the icons'
				let source = documents.get(&drawing.source).map(|source| (source.icon_set.grid_units, source.icon_set.keylines.clone()));
				let Some(document) = documents.get_mut(&document_id) else { return };
				if let Some((grid_units, keylines)) = source {
					document.icon_set.grid_units = grid_units;
					document.icon_set.keylines = keylines;
				}
				document.icon_set.base_size = size;
				let spacing = size / document.icon_set.grid_units.max(1) as f64;
				document.snapping_state.grid.rectangular_spacing = DVec2::splat(spacing);
				document.snapping_state.grid.origin = DVec2::ZERO;
				document.snapping_state.grid.origin_follows_artboard = true;
				let artboard = NodeId::new();
				responses.add(GraphOperationMessage::NewArtboard {
					id: artboard,
					location: DVec2::ZERO,
					dimensions: DVec2::splat(size),
					background: Color::WHITE,
					clip: false,
				});
				responses.add(NodeGraphMessage::SetDisplayName {
					node_id: artboard,
					network_path: Vec::new(),
					alias: "Guides".to_string(),
					skip_adding_history_step: true,
				});
				if !svg.is_empty() {
					responses.add(GraphOperationMessage::NewSvg {
						id: NodeId::new(),
						svg,
						transform: DAffine2::IDENTITY,
						parent: LayerNodeIdentifier::new_unchecked(artboard),
						insert_index: 0,
						center: false,
					});
				}
				responses.add(NodeGraphMessage::RunDocumentGraph);
				responses.add(DeferMessage::AfterGraphRun {
					messages: vec![DocumentMessage::ZoomCanvasToFitAll.into()],
				});
				self.status = "Draw the guides with any tool, then click Apply to Guides in the Guide Geometry tab".into();
			}
			IconSetMessage::ApplyGuideDrawing => {
				let Some(drawing) = self.guide_drawing.filter(|drawing| drawing.document == document_id) else { return };
				let Some(document) = documents.get(&document_id) else { return };
				let shapes = drawn_guide_shapes(document);
				self.guide_drawing = None;
				self.status = format!("{} guide{} drawn", shapes.len(), if shapes.len() == 1 { "" } else { "s" });
				responses.add(PortfolioMessage::SelectDocument { document_id: drawing.source });
				responses.add(IconSetMessage::SetGuideShapes { size: drawing.size, shapes });
				responses.add(PortfolioMessage::CloseDocument { document_id: drawing.document });
			}
			IconSetMessage::CancelGuideDrawing => {
				let Some(drawing) = self.guide_drawing.filter(|drawing| drawing.document == document_id) else { return };
				self.guide_drawing = None;
				responses.add(PortfolioMessage::SelectDocument { document_id: drawing.source });
				responses.add(PortfolioMessage::CloseDocument { document_id: drawing.document });
			}
			IconSetMessage::SetGuideShapes { size, shapes } => {
				let Some(document) = documents.get(&document_id) else { return };
				let mut config = document.icon_set.clone();
				match size.and_then(|size| config.guides.sizes.iter_mut().find(|own| (own.size - size).abs() < 0.01)) {
					Some(own) => own.shapes = shapes,
					None => config.guides.shared = shapes,
				}
				config.guides.visible = true;
				responses.add(IconSetMessage::UpdateConfig {
					config: Box::new(config),
					label: Some("Draw Guides".into()),
				});
			}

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
			IconSetMessage::ImportGuideSvg { svg } => {
				let Some(document) = documents.get(&document_id) else { return };
				let mut config = document.icon_set.clone();
				// The set being edited takes the guides (a size without its own set edits the shared one)
				let own_size = self.guide_size.filter(|&size| config.guides.own(size).is_some());
				let target_size = own_size.unwrap_or(config.base_size);
				let shapes = guide_shapes_from_svg(&svg, target_size);
				if shapes.is_empty() {
					responses.add(DialogMessage::DisplayDialogError {
						title: "No guides found".into(),
						description: "This file has no outlines to use as guides.".into(),
					});
					return;
				}
				let count = shapes.len();
				match own_size.and_then(|size| config.guides.sizes.iter_mut().find(|own| (own.size - size).abs() < 0.01)) {
					Some(own) => own.shapes.extend(shapes),
					None => config.guides.shared.extend(shapes),
				}
				config.guides.visible = true;
				self.status = format!("Loaded {count} guide outline{} from SVG", if count == 1 { "" } else { "s" });
				responses.add(IconSetMessage::UpdateConfig {
					config: Box::new(config),
					label: Some("Load Guides from SVG".into()),
				});
			}
			IconSetMessage::ImportReference { name, svg, raster } => {
				let Some(document) = documents.get(&document_id) else { return };
				let size = match (&svg, &raster) {
					(Some(svg), _) => usvg::Tree::from_str(svg, &usvg::Options::default())
						.ok()
						.map(|tree| DVec2::new(tree.size().width() as f64, tree.size().height() as f64)),
					(None, Some(data)) => graphene_std::raster::Image::encoded_size(data).map(|size| {
						let size: glam::UVec2 = size.into();
						size.as_dvec2()
					}),
					(None, None) => None,
				};
				let Some(size) = size.filter(|size| size.x >= 1. && size.y >= 1.) else {
					responses.add(DialogMessage::DisplayDialogError {
						title: "Unsupported reference".into(),
						description: "This file could not be read as a picture or SVG.".into(),
					});
					return;
				};

				// Beside the icons on the left, past any earlier references, so it never covers an icon
				let interface = &document.network_interface;
				let every_artboard: Vec<(DVec2, DVec2)> = interface
					.all_artboards()
					.into_iter()
					.map(|layer| {
						let node = layer.to_node();
						(
							artboard_value(interface, node, ARTBOARD_LOCATION_INPUT_INDEX).unwrap_or_default(),
							artboard_value(interface, node, ARTBOARD_DIMENSIONS_INPUT_INDEX).unwrap_or_default(),
						)
					})
					.collect();
				let location = if every_artboard.is_empty() {
					DVec2::ZERO
				} else {
					let left = every_artboard.iter().map(|(location, _)| location.x).fold(f64::INFINITY, f64::min);
					let top = every_artboard.iter().map(|(location, _)| location.y).fold(f64::INFINITY, f64::min);
					DVec2::new(left - size.x - 64., top).round()
				};

				responses.add(DocumentMessage::AddTransaction);
				responses.add(DocumentMessage::NameInteraction {
					action: "Added a Reference Image".into(),
				});
				if every_artboard.is_empty() {
					remove_canvas_background(document, responses);
				}
				let artboard = NodeId::new();
				let artboard_layer = LayerNodeIdentifier::new_unchecked(artboard);
				responses.add(GraphOperationMessage::NewArtboard {
					id: artboard,
					location,
					dimensions: size,
					background: Color::TRANSPARENT,
					clip: false,
				});
				let label = name.clone().unwrap_or_else(|| "Image".into());
				responses.add(NodeGraphMessage::SetDisplayName {
					node_id: artboard,
					network_path: Vec::new(),
					alias: format!("{REFERENCE_PREFIX}{label}"),
					skip_adding_history_step: true,
				});
				let parent_and_insert_index = Some((artboard_layer, 0));
				match (svg, raster) {
					(Some(svg), _) => responses.add(DocumentMessage::InsertSvg {
						name,
						svg,
						mouse: None,
						parent_and_insert_index,
						place_at_origin: true,
					}),
					(None, Some(data)) => responses.add(DocumentMessage::InsertImage {
						name,
						data: data.into(),
						size: size.as_uvec2(),
						mouse: None,
						parent_and_insert_index,
						place_at_origin: true,
					}),
					(None, None) => {}
				}
				responses.add(GraphOperationMessage::OpacitySet { layer: artboard_layer, opacity: 0.5 });
				responses.add(NodeGraphMessage::SetLocked {
					node_id: artboard,
					network_path: Vec::new(),
					locked: true,
				});
				responses.add(NodeGraphMessage::SelectedNodesSet { nodes: Vec::new() });
				responses.add(NodeGraphMessage::RunDocumentGraph);
				responses.add(NodeGraphMessage::SendGraph);
				responses.add(DeferMessage::AfterGraphRun {
					messages: vec![DocumentMessage::ZoomCanvasToFitAll.into()],
				});
				self.status = "Added a reference image beside the icons. It is locked and half see-through, and it is left out of icons, variants and exports. Unlock it in the Layers panel to move, resize or delete it.".into();
			}
			IconSetMessage::AddPathOperation { operation } => {
				let Some(document) = documents.get_mut(&document_id) else { return };
				let (identifier, action) = match operation {
					PathOperation::OffsetPath => (graphene_std::vector::offset_path::IDENTIFIER, "Added Offset Path"),
					PathOperation::Simplify => (graphene_std::vector::simplify::IDENTIFIER, "Simplified Paths"),
					PathOperation::Smooth => (graphene_std::vector::smooth_anchors::IDENTIFIER, "Smoothed Paths"),
					PathOperation::ClosePaths => (graphene_std::vector::close_paths::IDENTIFIER, "Closed Paths"),
					PathOperation::ReversePaths => (graphene_std::vector::reverse_paths::IDENTIFIER, "Reversed Paths"),
				};
				insert_chain_node(document, identifier, action, responses);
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
				let value_changed = document
					.icon_set
					.variables
					.get(index)
					.is_some_and(|old| old.number != variable.number || old.color != variable.color || old.kind != variable.kind);
				if let Some(slot) = document.icon_set.variables.get_mut(index) {
					// The layout that sent this edit may be older than the latest bindings
					let bindings = std::mem::take(&mut slot.bindings);
					*slot = GlobalVariable { bindings, ..variable };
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
					RenderPurpose::Export {
						name,
						location,
						size,
						raster: raster_kind,
					} => {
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
									Ok(bytes) => {
										let path = job.path(&name, file_type.extension());
										job.files.push((path, bytes));
									}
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

	/// The base icons a batch action applies to: the checked ones, or else the icons of the selection.
	fn batch_bases(&self, document: &DocumentMessageHandler) -> Vec<u64> {
		let (families, _) = families(document, false);
		let is_base = |node: &u64| families.iter().any(|family| family.base == *node);
		let checked: Vec<u64> = families.iter().map(|family| family.base).filter(|base| self.checked.contains(base)).collect();
		if !checked.is_empty() {
			return checked;
		}
		selected_artboards(document).into_iter().filter(is_base).collect()
	}

	/// Keeps the layout order in step with the artboards: new artboards that aren't variants join the end.
	fn sync_order(&mut self, document: &mut DocumentMessageHandler) {
		let (families, _) = families(document, false);
		let bases: Vec<u64> = families.iter().map(|family| family.base).collect();
		let mut order: Vec<u64> = document.icon_set.order.iter().copied().filter(|base| bases.contains(base)).collect();
		for base in bases.iter().copied() {
			if !order.contains(&base) {
				order.push(base);
			}
		}

		// Icons of a folder are laid out together, folders first in their listed order
		let config = &mut document.icon_set;
		for folder in &mut config.folders {
			folder.icons.retain(|icon| bases.contains(icon));
		}
		let mut grouped: Vec<u64> = config.folders.iter().flat_map(|folder| folder.icons.iter().copied()).collect();
		grouped.extend(order.into_iter().filter(|base| config.folder_of(*base).is_none()));
		config.order = grouped;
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
		let backdrop = config
			.themes
			.iter()
			.find(|theme| theme.name == config.base_theme)
			.and_then(|theme| color_from_hex(&theme.backdrop))
			.unwrap_or(Color::WHITE);

		responses.add(DocumentMessage::AddTransaction);
		responses.add(DocumentMessage::NameInteraction { action: "Added an Icon".into() });

		if families.is_empty() {
			remove_canvas_background(document, responses);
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

	fn import_sheet(&mut self, document: &mut DocumentMessageHandler, name: Option<String>, svg: &str, responses: &mut VecDeque<Message>) {
		let Some(sheet) = split_icon_sheet(svg) else {
			self.status = "That SVG isn't an icon sheet".into();
			return;
		};
		let config = document.icon_set.clone();
		let (families, _) = families(document, false);
		let backdrop = config
			.themes
			.iter()
			.find(|theme| theme.name == config.base_theme)
			.and_then(|theme| color_from_hex(&theme.backdrop))
			.unwrap_or(Color::WHITE);

		responses.add(DocumentMessage::AddTransaction);
		responses.add(DocumentMessage::NameInteraction {
			action: format!("Imported {} Icons", sheet.icons.len()),
		});
		if families.is_empty() {
			remove_canvas_background(document, responses);
		}

		let mut taken: HashSet<String> = families.iter().map(|family| family.id.clone()).collect();
		let mut artboards = Vec::new();
		for icon in &sheet.icons {
			let mut id_name = icon.name.clone();
			let mut number = 2;
			while !taken.insert(id_name.clone()) {
				id_name = format!("{}-{number}", icon.name);
				number += 1;
			}

			let artboard = NodeId::new();
			responses.add(GraphOperationMessage::NewArtboard {
				id: artboard,
				location: DVec2::ZERO,
				dimensions: DVec2::splat(config.base_size),
				background: backdrop,
				clip: true,
			});
			responses.add(NodeGraphMessage::SetDisplayName {
				node_id: artboard,
				network_path: Vec::new(),
				alias: id_name,
				skip_adding_history_step: true,
			});
			responses.add(GraphOperationMessage::NewSvg {
				id: NodeId::new(),
				svg: icon.svg(sheet.cell, config.base_size),
				transform: DAffine2::IDENTITY,
				parent: LayerNodeIdentifier::new_unchecked(artboard),
				insert_index: 0,
				center: false,
			});
			document.icon_set.order.push(artboard.0);
			artboards.push(artboard.0);

			if let Some(folder_name) = &icon.folder {
				let config = &mut document.icon_set;
				let index = match config.folders.iter().position(|folder| &folder.name == folder_name) {
					Some(index) => index,
					None => {
						config.folders.push(IconFolder {
							name: folder_name.clone(),
							..Default::default()
						});
						config.folders.len() - 1
					}
				};
				config.folders[index].icons.push(artboard.0);
			}
		}

		// The icons were drawn for a smaller (or larger) cell, and scaling a layer leaves its strokes as they were
		let factor = config.base_size / sheet.cell;
		if (factor - 1.).abs() > 1e-9 {
			responses.add(IconSetMessage::ScaleStrokes { artboards, factor });
		}
		responses.add(IconSetMessage::ReflowWithinTransaction);
		responses.add(NodeGraphMessage::RunDocumentGraph);
		responses.add(DeferMessage::AfterGraphRun {
			messages: vec![DocumentMessage::ZoomCanvasToFitAll.into()],
		});

		let source = name.map(|name| format!(" from {name}")).unwrap_or_default();
		self.status = format!(
			"Imported {} icons{source}: {}×{} cells scaled to {}×{}",
			sheet.icons.len(),
			format_number(sheet.cell),
			format_number(sheet.cell),
			format_number(config.base_size),
			format_number(config.base_size)
		);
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
				responses.add(DocumentMessage::NameInteraction {
					action: "Reflowed the Icon Layout".into(),
				});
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
		// Every color picker offers the palette and the color variables
		let swatches = picker_swatches(document);
		if swatches != self.picker_swatches {
			self.picker_swatches = swatches.clone();
			responses.add(ColorPickerMessage::SetSwatches { swatches });
		}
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
				layout: variables_layout(document, self.guide_size),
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
		let mut folders = HashMap::new();
		for family in &families {
			let folder = config.folder_of(family.base).map(|index| config.folders[index].name.clone());
			if let Some(folder) = &folder {
				folders.insert(variant_id(&family.id, config.base_size, &config.base_theme), folder.clone());
				folders.insert(family.id.clone(), folder.clone());
				for variant in &family.variants {
					folders.insert(variant.id.clone(), folder.clone());
				}
			}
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
			folders,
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
				.flat_map(|(info, _)| {
					LayerNodeIdentifier::new_unchecked(NodeId(info.node))
						.children(document.metadata())
						.map(|layer| layer.to_node())
						.collect::<Vec<_>>()
				})
				.collect();
			responses.add(NodeGraphMessage::SelectedNodesSet { nodes: layers });
			responses.add(DocumentMessage::ExpandFillStrokeOnSelectedLayersNoTransaction);
			self.status = "Strokes were converted to fills. Export again to write the files (undo to restore the strokes).".into();
			let mut config = config.clone();
			config.export.strokes_to_fills = false;
			responses.add(IconSetMessage::UpdateConfig {
				config: Box::new(config),
				label: None,
			});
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

	fn finish_export(&mut self, mut job: ExportJob, document_name: &str, responses: &mut VecDeque<Message>) {
		let mut files = std::mem::take(&mut job.files);
		let mut svgs = std::mem::take(&mut job.svgs);
		svgs.sort_by(|a, b| a.0.cmp(&b.0));
		match job.options.mode {
			CombinedExport::PerIcon => files.extend(svgs.iter().map(|(name, svg, _, _)| (job.path(name, "svg"), svg.clone().into_bytes()))),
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

		// Each corner field shows the radius all selected shapes share there, and stays blank ("mixed") when they differ
		let interface = &document.network_interface;
		let radii: Vec<[f64; 4]> = layers
			.iter()
			.map(|&layer| layer_corner_radii(interface, layer))
			.collect();
		let shared = |values: &mut Vec<f64>| -> Option<f64> {
			let first = *values.first()?;
			values.iter().all(|value| (value - first).abs() < 1e-9).then_some(first)
		};
		let corner_fields = [BoxField::CornerTopLeft, BoxField::CornerTopRight, BoxField::CornerBottomRight, BoxField::CornerBottomLeft];
		for (index, field) in corner_fields.into_iter().enumerate() {
			match shared(&mut radii.iter().map(|radii| radii[index]).collect()) {
				Some(radius) => values.insert(field, radius),
				None => values.remove(&field),
			};
		}
		match shared(&mut radii.iter().flatten().copied().collect()) {
			Some(radius) => values.insert(BoxField::CornerAll, radius),
			None => values.remove(&BoxField::CornerAll),
		};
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
		for &layer in &layers {
			responses.add(GraphOperationMessage::TransformChange {
				layer,
				transform: viewport_transform,
				transform_in: TransformIn::Viewport,
				skip_rerender: false,
			});
		}
		// Rectangles take the new size as width and height rather than a stretch, so their rounded corners stay circular
		responses.add(IconSetMessage::BakeRectangleScales {
			layers: layers.iter().map(|layer| layer.to_node().0).collect(),
		});
		self.box_state.source.clear();
		self.box_state.edited = false;
	}

	fn apply_corners(&mut self, document: &mut DocumentMessageHandler, responses: &mut VecDeque<Message>) {
		let values = &self.box_state.values;
		let fields = [BoxField::CornerTopLeft, BoxField::CornerTopRight, BoxField::CornerBottomRight, BoxField::CornerBottomLeft];
		let layers = selected_non_artboard_layers(document);
		if layers.is_empty() {
			return;
		}
		responses.add(DocumentMessage::AddTransaction);
		responses.add(DocumentMessage::NameInteraction {
			action: format!("Rounded Corners on {} Layers", layers.len()),
		});
		for layer in layers {
			// A corner left blank because the shapes differ there keeps each shape's own radius
			let current = layer_corner_radii(&document.network_interface, layer);
			let mut radii = [0.; 4];
			for (index, field) in fields.iter().enumerate() {
				radii[index] = values.get(field).copied().unwrap_or(current[index]);
			}
			let uniform = radii.iter().all(|&radius| (radius - radii[0]).abs() < 1e-9);
			crate::messages::tool::common_functionality::corner_radius_handles::bake_rectangle_scale(document, layer, responses);
			set_corner_radii(document, layer, &radii, uniform, responses);
		}
	}

	// =======
	// Layouts
	// =======

	/// The Guide Geometry tab: showing and snapping to the guides, picking the set to edit, and drawing or loading it.
	/// In the document the guides are being drawn in, it applies the drawing instead.
	fn guides_toolbar(&self, config: &IconSetConfig) -> Vec<WidgetInstance> {
		if self.guide_drawing.is_some_and(|drawing| Some(drawing.document) == self.active_document) {
			return vec![
				TextLabel::new("Drawing the guides: every outline on the artboard becomes a guide.").widget_instance(),
				unrelated(),
				TextButton::new("Apply to Guides")
					.icon("Checkmark")
					.emphasized(true)
					.tooltip_description("Replaces the guides with the outlines drawn here and goes back to the icons.")
					.on_commit(|_| IconSetMessage::ApplyGuideDrawing.into())
					.widget_instance(),
				TextButton::new("Discard")
					.icon("Close")
					.tooltip_description("Goes back to the icons without changing the guides.")
					.on_commit(|_| IconSetMessage::CancelGuideDrawing.into())
					.widget_instance(),
			];
		}

		let guides = &config.guides;
		let toggle = |checked: bool, icon: &str, name: &str, label: &str, description: &str, edit: fn(&mut IconSetConfig, bool)| {
			let checkbox_id = CheckboxId::new();
			[
				CheckboxInput::new(checked)
					.icon(icon)
					.for_label(checkbox_id)
					.tooltip_label(label)
					.tooltip_description(description)
					.on_update(edit_config(config, move |config, input: &CheckboxInput| edit(config, input.checked)))
					.widget_instance(),
				TextLabel::new(name).for_checkbox(checkbox_id).widget_instance(),
			]
		};
		let mut widgets = Vec::new();
		widgets.extend(toggle(guides.visible, "Overlays", "Show", "Show Guides", "Draws the guides as hairlines in every icon.", |config, value| {
			config.guides.visible = value
		}));
		widgets.extend(toggle(guides.snap, "Snapping", "Snap", "Snap to Guides", "Lets drawing and moving snap to the guides.", |config, value| {
			config.guides.snap = value
		}));
		widgets.extend(toggle(
			guides.in_front,
			"Layer",
			"In Front",
			"Guides in Front",
			"On: the guides are drawn over the artwork.\nOff: behind it, hidden wherever a shape covers them.",
			|config, value| config.guides.in_front = value,
		));
		widgets.push(unrelated());

		// Which set is edited: the shared one, or one icon size's own
		let sizes: Vec<f64> = std::iter::once(config.base_size).chain(config.target_sizes.iter().copied()).collect();
		let mut entries = vec![
			MenuListEntry::new("shared")
				.label("Shared (all sizes)")
				.on_update(|_| IconSetMessage::SetGuideEditSize { size: None }.into()),
		];
		for &size in &sizes {
			let own = guides.own(size).is_some();
			entries.push(
				MenuListEntry::new(format!("{size}"))
					.label(if own { format!("{} px (own set)", format_number(size)) } else { format!("{} px (shared, scaled)", format_number(size)) })
					.on_update(move |_| IconSetMessage::SetGuideEditSize { size: Some(size) }.into()),
			);
		}
		let selected = self.guide_size.and_then(|size| sizes.iter().position(|known| (known - size).abs() < 0.01)).map_or(0, |index| index + 1);
		widgets.push(
			DropdownInput::new(vec![entries])
				.selected_index(Some(selected as u32))
				.tooltip_label("Guide Set")
				.tooltip_description("The shared guides are drawn at the base size and scaled to every size without its own set.\nPick a size to give it its own guides (in the Variables panel), then draw or load them here.")
				.widget_instance(),
		);
		let own_missing = self.guide_size.filter(|&size| guides.own(size).is_none());
		if let Some(size) = own_missing {
			let factor = if config.base_size > 0. { size / config.base_size } else { 1. };
			widgets.push(
				TextButton::new("Give It Its Own Set")
					.icon("Add")
					.tooltip_description("Starts this size's own guides from the shared ones scaled to it, which can then be changed for this size alone.")
					.on_commit(edit_config(config, move |config, _: &()| {
						let shapes = config.guides.shared.iter().map(|shape| shape.clone().scaled(factor)).collect();
						config.guides.sizes.push(SizeGuides { size, shapes });
					}))
					.widget_instance(),
			);
		}
		let own_missing = own_missing.is_some();
		widgets.extend([
			TextButton::new("Draw…")
				.icon("VectorPenTool")
				.tooltip_label("Draw the Guides")
				.tooltip_description(if own_missing {
					"Opens the shared guides (this size has no set of its own) on a canvas of their own, to draw and change with every tool.\nApply to Guides there brings them back."
				} else {
					"Opens this guide set on a canvas of its own, to draw and change with every tool.\nApply to Guides there brings them back."
				})
				.on_commit(|_| IconSetMessage::DrawGuides.into())
				.widget_instance(),
			TextButton::new("SVG…")
				.icon("Folder")
				.tooltip_label("Load Guides from SVG")
				.tooltip_description("Adds the outlines of an SVG file to the guide set, scaled from the SVG's size to the icon size.")
				.on_commit(|_| IngestMessage::ImportGuide.into())
				.widget_instance(),
		]);
		widgets
	}

	fn toolbar_layout(&self, document: Option<&DocumentMessageHandler>) -> Layout {
		let tabs = [
			(ToolbarTab::Draw, "Draw"),
			(ToolbarTab::Modify, "Modify"),
			(ToolbarTab::GridAlign, "Grid & Align"),
			(ToolbarTab::Guides, "Guide Geometry"),
			(ToolbarTab::VariantsExport, "Variants & Export"),
		];
		// The first row is the tab strip (styled as tabs by the frontend, the open one emphasized), the second the open tab's tools
		let mut tab_row: Vec<WidgetInstance> = tabs
			.iter()
			.map(|&(tab, name)| {
				TextButton::new(name)
					.flush(true)
					.emphasized(tab == self.toolbar_tab)
					.on_commit(move |_| IconSetMessage::SetToolbarTab { tab }.into())
					.widget_instance()
			})
			.collect();

		// The command line, where tools and actions can be typed by name or alias, as in CAD programs
		let command_list = super::commands::COMMANDS
			.iter()
			.map(|(names, description)| format!("{}: {description}", names.join(" / ")))
			.collect::<Vec<_>>()
			.join("\n");
		// Undo and Redo are always at hand, also without a keyboard
		let has_document = document.is_some();
		tab_row.extend([
			unrelated(),
			IconButton::new("HistoryUndo", 24)
				.tooltip_label("Undo")
				.tooltip_shortcut(crate::messages::input_mapper::utility_types::macros::action_shortcut!(DocumentMessageDiscriminant::Undo))
				.disabled(!has_document)
				.on_update(|_| DocumentMessage::Undo.into())
				.widget_instance(),
			IconButton::new("HistoryRedo", 24)
				.tooltip_label("Redo")
				.tooltip_shortcut(crate::messages::input_mapper::utility_types::macros::action_shortcut!(DocumentMessageDiscriminant::Redo))
				.disabled(!has_document)
				.on_update(|_| DocumentMessage::Redo.into())
				.widget_instance(),
			unrelated(),
			TextInput::new("")
				.placeholder("Command (rect, pl, fillet 4, help…)")
				.suggestions(super::commands::completions())
				.sizing(WidgetSizing::fixed(240))
				.tooltip_label("Command Line")
				.tooltip_description(format!("Type a command and press Enter. Names and short aliases work, case doesn't matter.\n\n{command_list}"))
				.on_update(|input: &TextInput| IconSetMessage::RunCommand { text: input.value.clone() }.into())
				.widget_instance(),
			related(),
			TextLabel::new(&self.command_feedback)
				.italic(true)
				.tooltip_label("Commands")
				.tooltip_description(command_list)
				.widget_instance(),
		]);
		let mut widgets = Vec::new();

		let Some(document) = document else {
			widgets.push(TextLabel::new("Create or open a document to start an icon set").italic(true).widget_instance());
			return Layout(vec![LayoutGroup::row(tab_row), LayoutGroup::row(widgets)]);
		};
		let selected = selected_non_artboard_layers(document).len();
		let config = &document.icon_set;

		// Every tab's tools are sent, the open tab's first. The frontend stacks them in one place and shows only the first,
		// so the toolbar is always as tall as its tallest tab and does not change height when switching tabs or selecting.
		let mut rows = vec![LayoutGroup::row(tab_row)];
		let order = std::iter::once(self.toolbar_tab).chain(tabs.iter().map(|&(tab, _)| tab).filter(|&tab| tab != self.toolbar_tab));
		for tab in order {
			let mut widgets: Vec<WidgetInstance> = Vec::new();
			match tab {
				ToolbarTab::Draw => {
					widgets.extend([
					tool("GeneralSelectTool", "Select and Transform", || ToolMessage::ActivateToolSelect.into()),
					tool("GeneralNavigateTool", "Pan and Zoom", || ToolMessage::ActivateToolNavigate.into()),
					tool("VectorRectangleTool", "Rectangle", || ToolMessage::ActivateToolShapeRectangle.into()),
					tool("VectorEllipseTool", "Circle and Ellipse", || ToolMessage::ActivateToolShapeEllipse.into()),
					tool("VectorPolygonTool", "Polygon, Star and More Shapes", || ToolMessage::ActivateToolShape.into()),
					tool("VectorLineTool", "Line", || ToolMessage::ActivateToolShapeLine.into()),
					tool("VectorPenTool", "Pen: click for corners, drag for curves. Right-click ends the line", || Message::Batched {
						messages: Box::new([
							ToolMessage::ActivateToolPen.into(),
							PenToolMessage::UpdateOptions { options: PenOptionsUpdate::Polyline(false) }.into(),
						]),
					}),
					tool("VectorPolylineTool", "Polyline: click each point, straight lines only. Right-click (or long press) ends the line", || Message::Batched {
						messages: Box::new([
							ToolMessage::ActivateToolPen.into(),
							PenToolMessage::UpdateOptions { options: PenOptionsUpdate::Polyline(true) }.into(),
						]),
					}),
					tool("VectorSplineTool", "Spline: click each point of a smooth curve. Right-click (or long press) ends the line", || ToolMessage::ActivateToolSpline.into()),
					tool("VectorFreehandTool", "Freehand", || ToolMessage::ActivateToolFreehand.into()),
					tool("VectorPathTool", "Edit Path Points", || ToolMessage::ActivateToolPath.into()),
					tool("VectorCornerTool", "Corner Styles (round, chamfer, smooth, inverted) per corner", || ToolMessage::ActivateToolCorner.into()),
					tool("VectorTrimTool", "Trim: cut away a piece between crossings", || ToolMessage::ActivateToolTrim.into()),
					tool("VectorTextTool", "Text", || ToolMessage::ActivateToolText.into()),
					related(),
					action(
						"NodeRoundCorners",
						"Round Corners",
						"Select a rectangle with the Select tool and drag the dot inside a corner to round it (hold Shift to round all four).\nThis button applies the Box Editor's corner radii to every selected shape, including paths and polylines.",
						selected == 0,
						move || IconSetMessage::ApplyCorners.into(),
					),
					related(),
					tool("GeneralFillTool", "Fill", || ToolMessage::ActivateToolFill.into()),
					tool("GeneralGradientTool", "Gradient", || ToolMessage::ActivateToolGradient.into()),
					tool("GeneralEyedropperTool", "Eyedropper", || ToolMessage::ActivateToolEyedropper.into()),
					unrelated(),
					TextButton::new("New Icon").icon("Add").tooltip_description("Adds an artboard for a new base icon to the set.").on_commit(|_| IconSetMessage::NewIcon.into()).widget_instance(),
					TextButton::new("Reference")
						.icon("Image")
						.tooltip_label("Import Reference Image")
						.tooltip_description("Imports a picture or SVG only to look at or trace. It is locked and half see-through, and it never becomes part of an icon, a variant or an export.")
						.on_commit(|_| IngestMessage::ImportReference.into())
						.widget_instance(),
					unrelated(),
					CheckboxInput::new(config.keylines.visible)
						.icon("IconsGrid")
						.tooltip_label("Keylines")
						.tooltip_description("Shows the keyline guides (circle, square, tall and wide rectangles, diagonals) in every icon.\nYour own guides, which can be snapped to, are set up in the Guide Geometry tab.")
						.on_update(edit_config(config, |config, input: &CheckboxInput| config.keylines.visible = input.checked))
						.widget_instance(),
				]);
				}
				ToolbarTab::Modify => {
					let none = selected == 0;
					let boolean = |operation: BooleanOperation, icon: &str, label: &str, description: &str| {
						action(icon, label, description, none, move || {
							DocumentMessage::GroupSelectedLayers {
								group_folder_type: GroupFolderType::BooleanOperation(operation),
							}
							.into()
						})
					};
					widgets.extend([
						boolean(BooleanOperation::Union, "BooleanUnion", "Live Union", "Merges the selected shapes. They stay editable until flattened."),
						boolean(BooleanOperation::SubtractFront, "BooleanSubtractFront", "Live Subtract", "Cuts the upper shapes out of the lowest one."),
						boolean(BooleanOperation::Intersect, "BooleanIntersect", "Live Intersect", "Keeps only where the shapes overlap."),
						boolean(BooleanOperation::Difference, "BooleanDifference", "Live Exclude", "Keeps the areas covered by an odd number of shapes."),
						action("NodePath", "Flatten", "Makes the result an editable path, ending the live operation.", none, move || {
							NodeGraphMessage::AddPathNode.into()
						}),
						unrelated(),
						action("ExpandFillStroke", "Stroke to Fill", "Converts the selected strokes into filled outlines.", none, move || {
							DocumentMessage::ExpandFillStrokeOnSelectedLayers.into()
						}),
						action("NodeRoundCorners", "Round Corners", "Applies the Box Editor's corner radii to the selected shapes.", none, move || {
							IconSetMessage::ApplyCorners.into()
						}),
						unrelated(),
						action("NodeMirror", "Mirror Symmetry", "Adds a live mirror copy of the selection.", none, move || {
							IconSetMessage::MirrorSelected.into()
						}),
						action("NodeRepeatRadial", "Radial Array", "Duplicates the selection around the center.", none, move || {
							IconSetMessage::RadialArraySelected.into()
						}),
						action("Copy", "Duplicate", "Duplicates the selected layers (Ctrl+D).", none, move || {
							DocumentMessage::DuplicateSelectedLayers.into()
						}),
						action("NodeGroup", "Group", "Groups the selected layers (Ctrl+G).", none, move || {
							DocumentMessage::GroupSelectedLayers {
								group_folder_type: GroupFolderType::Layer,
							}
							.into()
						}),
						action("Folder", "Ungroup", "Ungroups the selected groups (Ctrl+Shift+G).", none, move || {
							DocumentMessage::UngroupSelectedLayers.into()
						}),
						unrelated(),
						action(
							"NodeWeld",
							"Join",
							"Connects the selected lines and paths at their meeting ends into one continuous shape, closing it where the ends meet.",
							none,
							move || IconSetMessage::JoinSelected.into(),
						),
						path_operation(
							"NodeOffsetPath",
							"Offset Path",
							"Grows or shrinks the outline by a distance, set in the Properties panel.",
							none,
							PathOperation::OffsetPath,
						),
						path_operation("NodeSimplify", "Simplify", "Reduces the number of points while keeping the shape.", none, PathOperation::Simplify),
						path_operation("NodeSmoothAnchors", "Smooth", "Makes the points smooth by giving them curve handles.", none, PathOperation::Smooth),
						path_operation(
							"NodeClosePaths",
							"Close / Join Paths",
							"Closes open paths, joining their ends where they meet.",
							none,
							PathOperation::ClosePaths,
						),
						path_operation("NodeReversePaths", "Reverse Paths", "Reverses the direction the paths run in.", none, PathOperation::ReversePaths),
						action(
							"NodeSeparatePaths",
							"Split Path at Points",
							"Breaks the path at the points selected with the Edit Path Points tool (Shift+Delete there).",
							false,
							move || PathToolMessage::BreakPath.into(),
						),
						unrelated(),
						action("FlipHorizontal", "Flip Horizontal", "", none, move || {
							DocumentMessage::FlipSelectedLayers { flip_axis: FlipAxis::X }.into()
						}),
						action("FlipVertical", "Flip Vertical", "", none, move || DocumentMessage::FlipSelectedLayers { flip_axis: FlipAxis::Y }.into()),
						action("TurnNegative90", "Rotate 90° Counter-Clockwise", "", none, move || {
							DocumentMessage::RotateSelectedLayers { degrees: -90. }.into()
						}),
						action("TurnPositive90", "Rotate 90° Clockwise", "", none, move || {
							DocumentMessage::RotateSelectedLayers { degrees: 90. }.into()
						}),
						unrelated(),
						action(
							"Link",
							"Make Global Layer",
							"Shares the selected layers with every icon in the set. Editing them then changes all icons.",
							none,
							move || IconSetMessage::MakeSelectedLayersGlobal.into(),
						),
					]);
				}
				ToolbarTab::GridAlign => {
					let align = |icon: &str, label: &str, axis: AlignAxis, aggregate: AlignAggregate| {
						action(
							icon,
							label,
							"Then click the point to line the selection up with (it snaps to geometry). Enter lines it up with the selection itself instead.",
							selected < 1,
							move || {
								Message::Batched {
									messages: Box::new([ToolMessage::ActivateToolSelect.into(), SelectToolMessage::AlignToPoint { axis, aggregate }.into()]),
								}
							},
						)
					};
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
						// Toggles that show whether they're on, and rebuild the toolbar so they keep showing it
						CheckboxInput::new(document.snapping_state.grid_visible)
							.icon("Grid")
							.tooltip_label("Show Grid")
							.on_update(|input: &CheckboxInput| Message::Batched {
								messages: Box::new([DocumentMessage::GridVisibility { visible: input.checked }.into(), IconSetMessage::MarkDirty.into()]),
							})
							.widget_instance(),
						CheckboxInput::new(document.snapping_state.snapping_enabled)
							.icon("Snapping")
							.tooltip_label("Snapping")
							.tooltip_description("Snapping to the grid, the guides, and other shapes' points and edges.")
							.on_update(|input: &CheckboxInput| Message::Batched {
								messages: Box::new([
									DocumentMessage::SetSnapping {
										closure: Some(|state| &mut state.snapping_enabled),
										snapping_state: input.checked,
									}
									.into(),
									IconSetMessage::MarkDirty.into(),
								]),
							})
							.widget_instance(),
						unrelated(),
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
						action(
							"SwapHorizontal",
							"Distribute Horizontally",
							"Spaces the selected layers evenly from left to right.",
							selected < 3,
							move || IconSetMessage::Distribute { horizontal: true }.into(),
						),
						action(
							"SwapVertical",
							"Distribute Vertically",
							"Spaces the selected layers evenly from top to bottom.",
							selected < 3,
							move || IconSetMessage::Distribute { horizontal: false }.into(),
						),
					]);
				}
				ToolbarTab::Guides => widgets.extend(self.guides_toolbar(config)),
				ToolbarTab::VariantsExport => {
					let sizes_text = config.target_sizes.iter().map(|&size| format_number(size)).collect::<Vec<_>>().join(", ");
					let mode_entries = vec![
						[
							(CombinedExport::PerIcon, "One SVG per icon"),
							(CombinedExport::Sprite, "SVG sprite (<symbol>)"),
							(CombinedExport::Sheet, "Laid-out SVG sheet"),
						]
						.into_iter()
						.map(|(mode, name)| MenuListEntry::new(name).label(name).on_update(edit_config(config, move |config, _: &()| config.export.mode = mode)))
						.collect(),
					];
					let mode_index = [CombinedExport::PerIcon, CombinedExport::Sprite, CombinedExport::Sheet]
						.iter()
						.position(|&mode| mode == config.export.mode)
						.map(|index| index as u32);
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
								config.target_sizes = input
									.value
									.split([',', ' ', ';'])
									.filter_map(|part| part.trim().trim_end_matches("px").parse::<f64>().ok())
									.filter(|&size| size > 0.)
									.collect();
							}))
							.widget_instance(),
						TextLabel::new("Stroke").widget_instance(),
						NumberInput::new(Some(config.stroke_scaling * 100.))
							.unit("%")
							.min(0.)
							.max(100.)
							.tooltip_label("Stroke Scaling")
							.tooltip_description("How much strokes shrink with the geometry. 100% scales them proportionally; lower values keep smaller sizes bolder to preserve visual weight.")
							.on_update(edit_config(config, |config, input: &NumberInput| {
								config.stroke_scaling = input.value.unwrap_or(60.).clamp(0., 100.) / 100.
							}))
							.widget_instance(),
					]);
					// Every checkbox lives in one options popover, so the tab fits a single row
					let pixel_snap_id = CheckboxId::new();
					let mut options = vec![
						LayoutGroup::row(vec![TextLabel::new("Generation").bold(true).widget_instance()]),
						LayoutGroup::row(vec![
							CheckboxInput::new(config.pixel_snap)
								.for_label(pixel_snap_id)
								.tooltip_description("Rounds generated stroke weights to whole and half pixels so small sizes stay crisp.")
								.on_update(edit_config(config, |config, input: &CheckboxInput| config.pixel_snap = input.checked))
								.widget_instance(),
							TextLabel::new("Pixel snap").for_checkbox(pixel_snap_id).widget_instance(),
						]),
						LayoutGroup::row(vec![TextLabel::new("Export").bold(true).widget_instance()]),
					];
					options.extend(
						[
							option("Optimize", "Removes redundant markup from the output.", config.export.optimize, |e, v| e.optimize = v),
							option("Strokes → fills", "Converts strokes to fills before exporting.", config.export.strokes_to_fills, |e, v| {
								e.strokes_to_fills = v
							}),
							option("No width/height", "Keeps only the viewBox on each SVG.", config.export.omit_dimensions, |e, v| e.omit_dimensions = v),
							option("PNG", "Also exports PNG previews.", config.export.png, |e, v| e.png = v),
							option("WebP", "Also exports WebP previews.", config.export.webp, |e, v| e.webp = v),
						]
						.into_iter()
						.map(|widgets| LayoutGroup::row(widgets.to_vec())),
					);
					widgets.extend([
						unrelated(),
						// Generating, regenerating and reflowing share one button with a dropdown
						TextButton::new("Generate")
							.icon("Reload")
							.emphasized(true)
							.tooltip_description("Generates missing variants, regenerates a chosen scope, or reflows the layout. Each is one undo step.")
							.menu_list_children(vec![
								vec![
									MenuListEntry::new("generate")
										.label("Generate missing variants")
										.icon("Add")
										.on_update(|_| IconSetMessage::GenerateMissing.into()),
									MenuListEntry::new("reflow").label("Reflow layout").icon("Reload").on_update(|_| IconSetMessage::Reflow.into()),
								],
								vec![
									MenuListEntry::new("all")
										.label("Regenerate entire icon set")
										.on_update(|_| IconSetMessage::RequestRegenerate { scope: RegenerateScope::All }.into()),
									MenuListEntry::new("families").label("Regenerate selected icons and their variants").on_update(|_| {
										IconSetMessage::RequestRegenerate {
											scope: RegenerateScope::Families { bases: Vec::new() },
										}
										.into()
									}),
									MenuListEntry::new("variants").label("Regenerate selected variants").on_update(|_| {
										IconSetMessage::RequestRegenerate {
											scope: RegenerateScope::Variants { variants: Vec::new() },
										}
										.into()
									}),
									MenuListEntry::new("propagate").label("Apply selected variant to its related copies").on_update(|_| {
										IconSetMessage::RequestRegenerate {
											scope: RegenerateScope::PropagateFrom { variant: 0 },
										}
										.into()
									}),
								],
							])
							.widget_instance(),
						unrelated(),
						DropdownInput::new(mode_entries).selected_index(mode_index).tooltip_label("Export Format").widget_instance(),
						PopoverButton::new()
							.icon("Settings")
							.popover_layout(Layout(options))
							.tooltip_label("Generation and Export Options")
							.tooltip_description("Pixel snapping, SVG optimization, strokes to fills, dimensions, and PNG/WebP previews.")
							.widget_instance(),
						unrelated(),
					]);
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
			rows.push(LayoutGroup::row(widgets));
		}

		Layout(rows)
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
			rows.push(LayoutGroup::row(vec![
				TextButton::new("Adopt Artboards").on_commit(|_| IconSetMessage::AdoptArtboards.into()).widget_instance(),
			]));
			return Layout(rows);
		}

		let selected = selected_artboards(document);
		let any_expanded = !self.expanded.is_empty() || config.folders.iter().any(|folder| !folder.collapsed);
		rows.push(LayoutGroup::row(vec![
			TextLabel::new(format!("Icons ({})", families.len())).bold(true).widget_instance(),
			unrelated(),
			IconButton::new(if any_expanded { "KeyboardArrowUp" } else { "KeyboardArrowDown" }, 16)
				.tooltip_label(if any_expanded { "Collapse All" } else { "Expand All" })
				.tooltip_description("Shows or hides every folder's icons and every icon's variants.")
				.on_update(move |_| IconSetMessage::ExpandAll { expanded: !any_expanded }.into())
				.widget_instance(),
			IconButton::new("Folder", 16)
				.tooltip_label("New Folder")
				.tooltip_description(
					"Adds a folder holding the checked icons (or the selected ones). Folders group icons in this list, keep them together in the layout, and become folders in exported zip files.",
				)
				.on_update(|_| IconSetMessage::NewFolder.into())
				.widget_instance(),
		]));

		let duplicates_ref = &duplicates;
		for (index, folder) in config.folders.iter().enumerate() {
			let members: Vec<&FamilyView> = folder.icons.iter().filter_map(|base| families.iter().find(|family| family.base == *base)).collect();
			rows.push(LayoutGroup::row(vec![
				IconButton::new(if folder.collapsed { "KeyboardArrowRight" } else { "KeyboardArrowDown" }, 16)
					.tooltip_label(if folder.collapsed { "Expand Folder" } else { "Collapse Folder" })
					.on_update(move |_| IconSetMessage::ToggleFolder { index }.into())
					.widget_instance(),
				IconLabel::new(if folder.collapsed { "Folder" } else { "FolderOpen" }).widget_instance(),
				TextInput::new(&folder.name)
					.tooltip_label("Folder Name")
					.on_update(move |input: &TextInput| IconSetMessage::RenameFolder { index, name: input.value.clone() }.into())
					.widget_instance(),
				TextLabel::new(format!("{}", members.len())).tooltip_label("Icons in this folder").widget_instance(),
				IconButton::new("Add", 16)
					.tooltip_label("Move Here")
					.tooltip_description("Moves the checked icons (or the selected ones) into this folder.")
					.on_update(move |_| IconSetMessage::MoveToFolder { index: Some(index) }.into())
					.widget_instance(),
				IconButton::new("Trash", 16)
					.tooltip_label("Remove Folder")
					.tooltip_description("Removes the folder. Its icons are kept.")
					.on_update(move |_| IconSetMessage::DeleteFolder { index }.into())
					.widget_instance(),
			]));
			if !folder.collapsed {
				for family in members {
					self.push_family_rows(&mut rows, family, 1, &selected, duplicates_ref);
				}
			}
		}

		let unfiled: Vec<&FamilyView> = families.iter().filter(|family| config.folder_of(family.base).is_none()).collect();
		if !config.folders.is_empty() && !unfiled.is_empty() {
			rows.push(LayoutGroup::row(vec![
				TextLabel::new("Not in a folder").italic(true).widget_instance(),
				IconButton::new("Remove", 16)
					.tooltip_label("Take Out of Folders")
					.tooltip_description("Moves the checked icons (or the selected ones) out of their folders.")
					.on_update(|_| IconSetMessage::MoveToFolder { index: None }.into())
					.widget_instance(),
			]));
		}
		for family in unfiled {
			self.push_family_rows(&mut rows, family, 0, &selected, duplicates_ref);
		}

		let any_checked = !self.checked.is_empty();
		rows.push(LayoutGroup::row(vec![
			TextButton::new("Check All").on_commit(|_| IconSetMessage::CheckAll { checked: true }.into()).widget_instance(),
			TextButton::new("None")
				.disabled(!any_checked)
				.on_commit(|_| IconSetMessage::CheckAll { checked: false }.into())
				.widget_instance(),
			TextButton::new("Regenerate Checked")
				.disabled(!any_checked)
				.on_commit({
					let checked: Vec<u64> = self.checked.iter().copied().collect();
					move |_| {
						IconSetMessage::RequestRegenerate {
							scope: RegenerateScope::Families { bases: checked.clone() },
						}
						.into()
					}
				})
				.widget_instance(),
			TextButton::new("Delete Checked")
				.disabled(!any_checked)
				.on_commit(|_| IconSetMessage::DeleteChecked.into())
				.widget_instance(),
		]));

		if !config.global_layers.is_empty() {
			rows.push(heading("Global layers"));
			for global in &config.global_layers {
				rows.push(note(&format!("🌐 {} — shared by {} icons", global.name, global.instances.len())));
			}
		}

		Layout(rows)
	}

	/// The Icon List rows of one icon: its own row, then (when expanded) one smaller row per variant.
	fn push_family_rows(&self, rows: &mut Vec<LayoutGroup>, family: &FamilyView, indent: u32, selected: &[u64], duplicates: &HashSet<String>) {
		let base = family.base;
		let is_selected = selected.contains(&base);
		let expanded = self.expanded.contains(&base);
		let indent_widget = |depth: u32| TextLabel::new("").sizing(WidgetSizing::fixed(16 * depth)).widget_instance();

		let mut row = Vec::new();
		if indent > 0 {
			row.push(indent_widget(indent));
		}
		if family.variants.is_empty() {
			row.push(indent_widget(1));
		} else {
			row.push(
				IconButton::new(if expanded { "KeyboardArrowDown" } else { "KeyboardArrowRight" }, 16)
					.tooltip_label(if expanded { "Hide Variants" } else { "Show Variants" })
					.tooltip_description(format!("{} variants", family.variants.len()))
					.on_update(move |_| IconSetMessage::ToggleExpanded { base }.into())
					.widget_instance(),
			);
		}
		row.extend([
			CheckboxInput::new(self.checked.contains(&base))
				.tooltip_description("Checks this icon for batch actions.")
				.on_update(move |_| IconSetMessage::ToggleChecked { artboard: base }.into())
				.widget_instance(),
			TextInput::new(&family.id)
				.tooltip_label("Base ID")
				.tooltip_description("The icon's ID. Its variants are named after it, like id_32x32_dark.")
				.on_update(move |input: &TextInput| IconSetMessage::RenameIcon { base, id: input.value.clone() }.into())
				.widget_instance(),
			IconButton::new(if is_selected { "FrameSelected" } else { "FrameAll" }, 16)
				.tooltip_label("Select and Show")
				.emphasized(is_selected)
				.on_update(move |_| IconSetMessage::SelectArtboard { artboard: base, extend: false }.into())
				.widget_instance(),
			IconButton::new("Reload", 16)
				.tooltip_label("Regenerate This Icon's Variants")
				.on_update(move |_| {
					IconSetMessage::RequestRegenerate {
						scope: RegenerateScope::Families { bases: vec![base] },
					}
					.into()
				})
				.widget_instance(),
		]);
		if duplicates.contains(&family.id) {
			row.push(
				TextLabel::new("⚠ duplicate ID")
					.tooltip_description("Another icon or variant has the same ID. Export uses IDs as file names.")
					.widget_instance(),
			);
		}
		rows.push(LayoutGroup::row(row));

		if !expanded {
			return;
		}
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
			// Variant rows are styled smaller and dimmer by the panel, which recognizes them by their flush name button
			let row = vec![
				indent_widget(indent + 2),
				CheckboxInput::new(self.checked.contains(&node))
					.on_update(move |_| IconSetMessage::ToggleChecked { artboard: node }.into())
					.widget_instance(),
				TextButton::new(format!("{}{badges}", variant.id))
					.flush(true)
					.narrow(true)
					.emphasized(is_selected)
					.tooltip_label(&variant.id)
					.tooltip_description(if variant.edited {
						format!("{lineage}\n✎ Edited by hand since it was generated.")
					} else {
						lineage
					})
					.on_commit(move |_| IconSetMessage::SelectArtboard { artboard: node, extend: false }.into())
					.widget_instance(),
				IconButton::new("Reload", 16)
					.tooltip_label("Regenerate This Variant")
					.on_update(move |_| {
						IconSetMessage::RequestRegenerate {
							scope: RegenerateScope::Variants { variants: vec![node] },
						}
						.into()
					})
					.widget_instance(),
				IconButton::new("Resync", 16)
					.tooltip_label("Apply to Related Copies")
					.tooltip_description("Uses this variant as the source and regenerates the icon's other variants from it.")
					.on_update(move |_| {
						IconSetMessage::RequestRegenerate {
							scope: RegenerateScope::PropagateFrom { variant: node },
						}
						.into()
					})
					.widget_instance(),
			];
			rows.push(LayoutGroup::row(row));
		}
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
				// Enter (or leaving the field) applies the typed value straight away
				.on_commit(move |_| {
					let corner = matches!(
						field,
						BoxField::CornerAll | BoxField::CornerTopLeft | BoxField::CornerTopRight | BoxField::CornerBottomRight | BoxField::CornerBottomLeft
					);
					if corner { IconSetMessage::ApplyCorners.into() } else { IconSetMessage::ApplyBox.into() }
				})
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
				.on_update(move |input: &NumberInput| {
					IconSetMessage::SetBoxIncrement {
						row,
						increment: input.value.unwrap_or(1.),
					}
					.into()
				})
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
		groups.extend(style_section(document));
		groups.extend(section("Size", BoxRow::Size, vec![field(BoxField::SizeX, "W", " px"), field(BoxField::SizeY, "H", " px")]));
		groups.extend(section("Scale", BoxRow::Scale, vec![field(BoxField::ScaleX, "X", "%"), field(BoxField::ScaleY, "Y", "%")]));
		groups.extend(section(
			"Position",
			BoxRow::Position,
			vec![field(BoxField::PositionX, "X", " px"), field(BoxField::PositionY, "Y", " px")],
		));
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

impl IconSetMessageHandler {
	/// Links the shapes whose fill or stroke has become the picked named color since it was picked
	fn resolve_pending_link(&mut self, document: &mut DocumentMessageHandler) {
		let Some(pending) = &mut self.pending_link else { return };
		let interface = &document.network_interface;
		let color = pending.color;
		let is_picked = |current: Option<Color>, before: Option<Color>| current.is_some_and(|current| same_color(current, color)) && !before.is_some_and(|before| same_color(before, color));
		let mut fills = Vec::new();
		let mut strokes = Vec::new();
		pending.layers.retain(|&(layer, fill_before, stroke_before)| {
			let identifier = LayerNodeIdentifier::new_unchecked(NodeId(layer));
			let fill = is_picked(graph_modification_utils::get_fill_color(identifier, interface), fill_before);
			let stroke = is_picked(graph_modification_utils::get_stroke_color(identifier, interface).flatten(), stroke_before);
			if fill {
				fills.push(layer);
			}
			if stroke {
				strokes.push(layer);
			}
			!fill && !stroke
		});
		let swatch = pending.swatch.clone();
		let expired = pending.layers.is_empty() || crate::messages::portfolio::sync::now_ms() - pending.picked_ms > PENDING_LINK_MS;
		if expired {
			self.pending_link = None;
		}
		if fills.is_empty() && strokes.is_empty() {
			return;
		}

		// A fill or stroke follows one named color at a time
		let config = &mut document.icon_set;
		for palette_color in &mut config.palette {
			palette_color.fills.retain(|layer| !fills.contains(layer));
			palette_color.strokes.retain(|layer| !strokes.contains(layer));
		}
		for variable in &mut config.variables {
			match variable.kind {
				VariableKind::FillColor => variable.bindings.retain(|layer| !fills.contains(layer)),
				VariableKind::StrokeColor => variable.bindings.retain(|layer| !strokes.contains(layer)),
				_ => {}
			}
		}
		let add = |list: &mut Vec<u64>, layers: &[u64]| {
			for layer in layers {
				if !list.contains(layer) {
					list.push(*layer);
				}
			}
		};
		if swatch.group == "Palette" {
			if let Some(palette_color) = config
				.palette
				.iter_mut()
				.find(|palette_color| palette_color.name == swatch.name && palette_color.color.eq_ignore_ascii_case(&swatch.color))
			{
				add(&mut palette_color.fills, &fills);
				add(&mut palette_color.strokes, &strokes);
			}
		} else if let Some(variable) = config.variables.iter_mut().find(|variable| variable.name == swatch.name && variable.kind.is_color()) {
			match variable.kind {
				VariableKind::FillColor => add(&mut variable.bindings, &fills),
				VariableKind::StrokeColor => add(&mut variable.bindings, &strokes),
				_ => {}
			}
		}
	}
}

/// Carries the palette's links over to its edited copy, and recolors the shapes linked to each palette color that changed.
/// A shape whose color was changed by hand since it was linked is let go instead.
fn follow_palette_edits(document: &mut DocumentMessageHandler, palette: &mut [PaletteColor], responses: &mut VecDeque<Message>) {
	let existing: HashSet<u64> = document.metadata().all_layers().map(|layer| layer.to_node().0).collect();
	let mut fill_changes = Vec::new();
	let mut stroke_changes = Vec::new();
	{
		let old = &document.icon_set.palette;
		let interface = &document.network_interface;
		let same_length = old.len() == palette.len();
		for (index, edited) in palette.iter_mut().enumerate() {
			// The layout that sent the edit may be older than the latest links, so they're taken from the document's palette
			let previous = old
				.get(index)
				.filter(|previous| same_length || previous.name == edited.name)
				.or_else(|| old.iter().find(|previous| previous.name == edited.name));
			let Some(previous) = previous else {
				edited.fills.clear();
				edited.strokes.clear();
				continue;
			};
			edited.fills = previous.fills.clone();
			edited.strokes = previous.strokes.clone();
			if previous.color.eq_ignore_ascii_case(&edited.color) {
				continue;
			}
			let (Some(from), Some(to)) = (color_from_hex(&previous.color), color_from_hex(&edited.color)) else { continue };
			let layer_of = |layer: u64| LayerNodeIdentifier::new_unchecked(NodeId(layer));
			edited.fills.retain(|&layer| {
				let follows = existing.contains(&layer) && graph_modification_utils::get_fill_color(layer_of(layer), interface).is_some_and(|fill| same_color(fill, from));
				if follows {
					fill_changes.push((layer_of(layer), to));
				}
				follows
			});
			edited.strokes.retain(|&layer| {
				let follows = existing.contains(&layer) && graph_modification_utils::get_stroke_color(layer_of(layer), interface).flatten().is_some_and(|stroke| same_color(stroke, from));
				if follows {
					stroke_changes.push((layer_of(layer), to));
				}
				follows
			});
		}
	}
	for (layer, color) in fill_changes {
		responses.add(GraphOperationMessage::FillColorSet { layer, color: Some(color) });
	}
	for (layer, color) in stroke_changes {
		set_stroke_color(&mut document.network_interface, layer, color, responses);
	}
}

/// The named color the selection's fill (or stroke) follows, when all the selected shapes follow the same one
fn linked_color_name(document: &DocumentMessageHandler, stroke: bool) -> Option<String> {
	let layers: Vec<u64> = graph_modification_utils::paintable_selected_layers(document).into_iter().map(|layer| layer.to_node().0).collect();
	if layers.is_empty() {
		return None;
	}
	let config = &document.icon_set;
	let palette = config.palette.iter().map(|color| (&color.name, if stroke { &color.strokes } else { &color.fills }));
	let kind = if stroke { VariableKind::StrokeColor } else { VariableKind::FillColor };
	let variables = config.variables.iter().filter(|variable| variable.kind == kind).map(|variable| (&variable.name, &variable.bindings));
	palette
		.chain(variables)
		.find(|(_, linked)| layers.iter().all(|layer| linked.contains(layer)))
		.map(|(name, _)| name.clone())
}

/// A shape's corner radii: a rectangle's own four, or the radius of a Round Corners node on any other shape
fn layer_corner_radii(interface: &NodeNetworkInterface, layer: LayerNodeIdentifier) -> [f64; 4] {
	rectangle_radii(interface, layer).unwrap_or_else(|| {
		let radius = graph_modification_utils::NodeGraphLayer::new(layer, interface)
			.find_node_inputs(&DefinitionIdentifier::ProtoNode(graphene_std::vector::round_corners::IDENTIFIER))
			.and_then(|inputs| match inputs.get(1).and_then(|input| input.as_value()) {
				Some(TaggedValue::Number(radius)) => Some(*radius),
				_ => None,
			})
			.unwrap_or(0.);
		[radius; 4]
	})
}

/// The stroke width the selected shapes share: `None` when they differ, `Some(None)` when none has a stroke
fn common_stroke_width(document: &DocumentMessageHandler) -> Option<Option<f64>> {
	let mut widths = graph_modification_utils::paintable_selected_layers(document)
		.into_iter()
		.filter_map(|layer| graph_modification_utils::get_stroke_width(layer, &document.network_interface));
	let Some(first) = widths.next() else { return Some(None) };
	widths.all(|width| (width - first).abs() < 1e-9).then_some(Some(first))
}

/// Fill, stroke and stroke width of the selection. Values the selected shapes don't share show as "mixed", and setting one applies it to all of them.
fn style_section(document: &DocumentMessageHandler) -> Vec<LayoutGroup> {
	let Some(fill) = graph_modification_utils::selected_fill_state(document) else { return Vec::new() };
	let stroke = graph_modification_utils::selected_stroke_state(document);

	let swatch = |choice: Option<FillChoice>| match choice {
		Some(choice) => (FillChoice::<SRGBA8>::from(&choice), false),
		None => (FillChoice::<SRGBA8>::None, true),
	};
	let fill_choice = match fill.enabled {
		Some(false) => Some(FillChoice::None),
		_ => fill.fill_choice,
	};
	let (fill_value, fill_mixed) = swatch(fill_choice);
	let stroke_choice = stroke.as_ref().and_then(|state| match state.enabled {
		Some(false) => Some(FillChoice::None),
		_ => state.optional_color.map(|color| color.map_or(FillChoice::None, FillChoice::Solid)),
	});
	let (stroke_value, stroke_mixed) = swatch(stroke_choice);
	let width = common_stroke_width(document);
	let mixed_note = |mixed: bool, what: &str| if mixed { format!("The selected shapes have different {what}s. Picking one sets it on all of them.") } else { String::new() };

	vec![
		LayoutGroup::row(vec![
			IconLabel::new("WorkingColors").widget_instance(),
			TextLabel::new("Style").bold(true).widget_instance(),
		]),
		LayoutGroup::row(vec![
			TextLabel::new("Fill").widget_instance(),
			ColorInput::new(fill_value)
				.mixed(fill_mixed)
				.tooltip_label(if fill_mixed { "Fill (mixed)" } else { "Fill" })
				.tooltip_description(mixed_note(fill_mixed, "fill"))
				.on_update(|input: &ColorInput| IconSetMessage::SetSelectionFill { color: input.value.as_solid().map(Color::from) }.into())
				.widget_instance(),
			unrelated(),
			TextLabel::new("Stroke").widget_instance(),
			ColorInput::new(stroke_value)
				.mixed(stroke_mixed)
				.tooltip_label(if stroke_mixed { "Stroke (mixed)" } else { "Stroke" })
				.tooltip_description(mixed_note(stroke_mixed, "stroke color"))
				.on_update(|input: &ColorInput| IconSetMessage::SetSelectionStroke { color: input.value.as_solid().map(Color::from) }.into())
				.widget_instance(),
		]),
		LayoutGroup::row(vec![
			TextLabel::new(match (linked_color_name(document, false), linked_color_name(document, true)) {
				(None, None) => String::new(),
				(Some(fill), None) => format!("◢ Fill follows {fill}"),
				(None, Some(stroke)) => format!("◢ Stroke follows {stroke}"),
				(Some(fill), Some(stroke)) => format!("◢ Fill follows {fill}, stroke {stroke}"),
			})
			.italic(true)
			.tooltip_description("Picked from a global color in the color picker, so it changes when that color is edited in the Colors tab. Picking any other color unlinks it.")
			.widget_instance(),
		]),
		LayoutGroup::row(vec![
			NumberInput::new(width.flatten())
				.label("Stroke Width")
				.unit(" px")
				.min(0.)
				.step(0.5)
				.tooltip_description(if width.is_none() { "Mixed: the selected shapes have different stroke widths. Typing one sets it on all of them." } else { "" })
				.on_update(|input: &NumberInput| IconSetMessage::SetSelectionStrokeWidth { width: input.value.unwrap_or_default() }.into())
				.widget_instance(),
		]),
	]
}

fn tool(icon: &str, label: &str, message: impl Fn() -> Message + Send + Sync + 'static) -> WidgetInstance {
	IconButton::new(icon, 24).tooltip_label(label).on_update(move |_| message()).widget_instance()
}

fn path_operation(icon: &str, label: &str, description: &str, disabled: bool, operation: PathOperation) -> WidgetInstance {
	action(icon, label, description, disabled, move || IconSetMessage::AddPathOperation { operation }.into())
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
		if target.source_theme != target.theme {
			format!(", colors {} → {}", target.source_theme, target.theme)
		} else {
			String::new()
		},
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

/// Deletes the locked white background an infinite canvas starts with, which the first artboard would otherwise adopt.
fn remove_canvas_background(document: &DocumentMessageHandler, responses: &mut VecDeque<Message>) {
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

/// Multiplies every stroke weight inside these artboards.
fn scale_strokes(document: &DocumentMessageHandler, artboards: &[u64], factor: f64, responses: &mut VecDeque<Message>) {
	let interface = &document.network_interface;
	let network = interface.document_network();
	let roots = artboards.iter().map(|&artboard| NodeId(artboard)).collect();
	for node_id in interface.upstream_flow_back_from_nodes(roots, &[], FlowType::UpstreamFlow) {
		let Some(node) = network.nodes.get(&node_id) else { continue };
		let is_stroke = matches!(&node.implementation, graph_craft::document::DocumentNodeImplementation::ProtoNode(id) if *id == graphene_std::vector::stroke::IDENTIFIER);
		if !is_stroke {
			continue;
		}
		let index = graphene_std::vector::stroke::WeightInput::INDEX;
		let Some(TaggedValue::Number(weight)) = node.inputs.get(index).and_then(|input| input.as_value()).map(|value| (*value).clone()) else {
			continue;
		};
		responses.add(NodeGraphMessage::SetInputValue {
			node_id,
			input_index: index,
			value: Box::new(TaggedValue::Number(weight * factor)),
		});
	}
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
	let Some(mut modify) = ModifyInputsContext::new_with_layer(layer, interface, responses) else {
		return;
	};
	let Some(node_id) = modify.existing_proto_node_id(graphene_std::vector::stroke::IDENTIFIER, true) else {
		return;
	};
	responses.add(NodeGraphMessage::SetInputValue {
		node_id,
		input_index: graphene_std::vector::stroke::PaintInput::INDEX,
		value: Box::new(TaggedValue::Color(color)),
	});
}

fn apply_variable(document: &mut DocumentMessageHandler, index: usize, responses: &mut VecDeque<Message>) {
	let Some(variable) = document.icon_set.variables.get(index).cloned() else { return };
	let existing: HashSet<u64> = document.metadata().all_layers().map(|layer| layer.to_node().0).collect();
	let layers: Vec<LayerNodeIdentifier> = variable
		.bindings
		.iter()
		.filter(|layer| existing.contains(layer))
		.map(|&layer| LayerNodeIdentifier::new_unchecked(NodeId(layer)))
		.collect();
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
		if is_reference(&document.network_interface, artboard) {
			continue;
		}
		for node_id in document
			.network_interface
			.upstream_flow_back_from_nodes(vec![artboard.to_node()], &[], FlowType::LayerChildrenUpstreamFlow)
		{
			let Some(node) = document.network_interface.document_network().nodes.get(&node_id) else {
				continue;
			};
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
	let all_artboards: Vec<LayerNodeIdentifier> = interface.all_artboards().into_iter().filter(|&layer| !is_reference(interface, layer)).collect();

	responses.add(DocumentMessage::AddTransaction);
	responses.add(DocumentMessage::NameInteraction {
		action: format!("Made {} Layers Global", layers.len()),
	});

	for layer in layers {
		let Some(home_artboard) = containing_artboard(interface, layer) else { continue };
		let Some(source) = interface
			.document_network()
			.nodes
			.get(&layer.to_node())
			.and_then(|node| node.inputs.get(1))
			.and_then(|input| input.as_node())
		else {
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

fn variables_layout(document: &DocumentMessageHandler, guide_size: Option<f64>) -> Layout {
	let config = &document.icon_set;
	let selected = selected_non_artboard_layers(document).len();
	let mut rows = vec![
		note("Named values reused across the set. Bind a variable to the selected layers; changing its value updates every bound layer in one undo step."),
		LayoutGroup::row(
			VariableKind::ALL
				.iter()
				.map(|&kind| {
					TextButton::new(format!("+ {}", kind.label()))
						.on_commit(move |_| IconSetMessage::AddVariable { kind }.into())
						.widget_instance()
				})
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
			IconButton::new("Trash", 16)
				.tooltip_label("Remove Variable")
				.on_update(move |_| IconSetMessage::RemoveVariable { index }.into())
				.widget_instance(),
		]);
		rows.push(LayoutGroup::row(row));
	}
	if !config.variables.is_empty() {
		rows.push(LayoutGroup::row(vec![
			TextButton::new("Apply All").on_commit(|_| IconSetMessage::ApplyAllVariables.into()).widget_instance(),
		]));
	}
	rows.extend(guides_section(config, guide_size));
	Layout(rows)
}

/// The outlines of an SVG file as guides, one per shape, with the file's size fitted to an icon of `size` pixels
fn guide_shapes_from_svg(svg: &str, size: f64) -> Vec<GuideShape> {
	fn collect(group: &usvg::Group, outlines: &mut Vec<kurbo::BezPath>) {
		for child in group.children() {
			match child {
				usvg::Node::Group(group) => collect(group, outlines),
				usvg::Node::Path(path) => {
					let mut outline = graphene_std::renderer::convert_usvg_path::convert_usvg_path(path);
					let t = path.abs_transform();
					outline.apply_affine(kurbo::Affine::new([t.sx as f64, t.ky as f64, t.kx as f64, t.sy as f64, t.tx as f64, t.ty as f64]));
					outlines.push(outline);
				}
				_ => {}
			}
		}
	}
	let Ok(tree) = usvg::Tree::from_str(svg, &usvg::Options::default()) else { return Vec::new() };
	let extent = (tree.size().width() as f64).max(tree.size().height() as f64);
	let scale = if extent > 0. { size / extent } else { 1. };
	let mut outlines = Vec::new();
	collect(tree.root(), &mut outlines);
	outlines
		.into_iter()
		.filter_map(|mut outline| {
			outline.apply_affine(kurbo::Affine::scale(scale));
			GuideShape::from_outline(&outline)
		})
		.collect()
}

/// The guides as an SVG of one icon, each an outline to draw with and change, for the guide drawing document
fn guide_drawing_svg(shapes: &[GuideShape], size: f64) -> String {
	let paths: Vec<String> = shapes
		.iter()
		.filter_map(|shape| shape.outline(DVec2::ZERO))
		.map(|outline| format!(r#"<path d="{}"/>"#, outline.to_svg()))
		.collect();
	if paths.is_empty() {
		return String::new();
	}
	let stroke = format_number(size / 96.);
	let size = format_number(size);
	format!(
		r##"<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="0 0 {size} {size}"><g fill="none" stroke="#00a8ff" stroke-width="{stroke}">{}</g></svg>"##,
		paths.join("")
	)
}

/// The outlines of everything drawn in a guide drawing document, measured from its artboard's corner, as guides
fn drawn_guide_shapes(document: &DocumentMessageHandler) -> Vec<GuideShape> {
	let metadata = document.metadata();
	let interface = &document.network_interface;
	let origin = artboards(document).first().map_or(DVec2::ZERO, |artboard| artboard.location);
	let mut shapes = Vec::new();
	for layer in metadata.all_layers() {
		if interface.is_artboard(&layer.to_node(), &[]) || layer.has_children(metadata) || !interface.is_visible(&layer.to_node(), &[]) {
			continue;
		}
		let transform = DAffine2::from_translation(-origin) * metadata.transform_to_document(layer);
		let affine = kurbo::Affine::new(transform.to_cols_array());
		for mut outline in metadata.layer_outline(layer) {
			outline.apply_affine(affine);
			shapes.extend(GuideShape::from_outline(&outline));
		}
	}
	shapes
}

/// Editing the guide circles and rectangles: one shared set scaled to every size, and any size's own set in its place
fn guides_section(config: &IconSetConfig, guide_size: Option<f64>) -> Vec<LayoutGroup> {
	let guides = &config.guides;
	let sizes: Vec<f64> = std::iter::once(config.base_size).chain(config.target_sizes.iter().copied()).collect();
	let guide_size = guide_size.filter(|size| sizes.iter().any(|known| (known - size).abs() < 0.01));
	let mut rows = vec![
		heading("Guide Geometry"),
		note("Circles, rectangles and outlines loaded from SVG files, drawn as hairlines in every icon, to snap to. They're never part of an icon or an export. The shared set is drawn at the base size and scales to every size; any size can have its own set instead."),
		LayoutGroup::row(vec![
			CheckboxInput::new(guides.visible)
				.icon("Overlays")
				.tooltip_label("Show Guides")
				.on_update(edit_config(config, |config, input: &CheckboxInput| config.guides.visible = input.checked))
				.widget_instance(),
			TextLabel::new("Show").widget_instance(),
			unrelated(),
			CheckboxInput::new(guides.snap)
				.icon("Snapping")
				.tooltip_label("Snap to Guides")
				.on_update(edit_config(config, |config, input: &CheckboxInput| config.guides.snap = input.checked))
				.widget_instance(),
			TextLabel::new("Snap").widget_instance(),
			unrelated(),
			CheckboxInput::new(guides.in_front)
				.icon("Layer")
				.tooltip_label("Guides in Front")
				.tooltip_description("On: the guides are drawn over the artwork.\nOff: behind it, hidden wherever a shape covers them.")
				.on_update(edit_config(config, |config, input: &CheckboxInput| config.guides.in_front = input.checked))
				.widget_instance(),
			TextLabel::new("In Front").widget_instance(),
		]),
	];

	// Which set is edited
	let mut entries = vec![
		RadioEntryData::new("shared")
			.label("Shared")
			.tooltip_label("Shared Guides")
			.tooltip_description("Drawn at the base size and scaled to every size without guides of its own.")
			.on_update(|_| IconSetMessage::SetGuideEditSize { size: None }.into()),
	];
	for &size in &sizes {
		let own = guides.own(size).is_some();
		entries.push(
			RadioEntryData::new(format!("{size}"))
				.label(if own { format!("{size}•") } else { format!("{size}") })
				.tooltip_label(format!("{size} px Guides"))
				.tooltip_description(if own { "This size has its own guides." } else { "This size shows the shared guides, scaled." })
				.on_update(move |_| IconSetMessage::SetGuideEditSize { size: Some(size) }.into()),
		);
	}
	let selected = guide_size.and_then(|size| sizes.iter().position(|known| (known - size).abs() < 0.01)).map_or(0, |index| index + 1);
	rows.push(LayoutGroup::row(vec![RadioInput::new(entries).selected_index(Some(selected as u32)).widget_instance()]));

	// A size without its own set shows the shared one, which it can take a copy of to change
	if let Some(size) = guide_size
		&& guides.own(size).is_none()
	{
		let factor = if config.base_size > 0. { size / config.base_size } else { 1. };
		rows.push(note(&format!("{size} px icons show the shared guides scaled by {:.0}%.", factor * 100.)));
		rows.push(LayoutGroup::row(vec![
			TextButton::new(format!("Give {size} px Its Own Guides"))
				.tooltip_description("Starts from the shared guides scaled to this size, which can then be changed for this size alone.")
				.on_commit(edit_config(config, move |config, _: &()| {
					let shapes = config.guides.shared.iter().map(|shape| shape.clone().scaled(factor)).collect();
					config.guides.sizes.push(SizeGuides { size, shapes });
				}))
				.widget_instance(),
		]));
		return rows;
	}

	let shapes: Vec<GuideShape> = match guide_size {
		Some(size) => guides.own(size).map(|own| own.shapes.clone()).unwrap_or_default(),
		None => guides.shared.clone(),
	};
	let reference = guide_size.unwrap_or(config.base_size);
	// Edits the shapes of the set being edited
	let edit_shapes = move |config: &mut IconSetConfig, change: &dyn Fn(&mut Vec<GuideShape>)| match guide_size {
		Some(size) => {
			if let Some(own) = config.guides.sizes.iter_mut().find(|own| (own.size - size).abs() < 0.01) {
				change(&mut own.shapes);
			}
		}
		None => change(&mut config.guides.shared),
	};

	for (index, shape) in shapes.iter().enumerate() {
		let field = |label: &str, value: f64, set: fn(&mut GuideShape, f64)| {
			NumberInput::new(Some(value))
				.label(label)
				.unit(" px")
				.step(0.5)
				.sizing(WidgetSizing::fixed(86))
				.on_update(edit_config(config, move |config, input: &NumberInput| {
					let Some(value) = input.value else { return };
					edit_shapes(config, &|shapes| {
						if let Some(shape) = shapes.get_mut(index) {
							set(shape, value);
						}
					});
				}))
				.widget_instance()
		};
		let kind = match shape.kind {
			GuideKind::Circle => "Circle",
			GuideKind::Rectangle => "Rect",
			GuideKind::Path => "SVG",
		};
		rows.push(LayoutGroup::row(vec![
			TextLabel::new(kind).sizing(WidgetSizing::fixed(40)).widget_instance(),
			field("X", shape.x, |shape, value| shape.x = value),
			field("Y", shape.y, |shape, value| shape.y = value),
			IconButton::new("Trash", 16)
				.tooltip_label("Remove Guide")
				.on_update(edit_config(config, move |config, _: &IconButton| {
					edit_shapes(config, &|shapes| {
						if index < shapes.len() {
							shapes.remove(index);
						}
					});
				}))
				.widget_instance(),
		]));
		rows.push(LayoutGroup::row(vec![
			TextLabel::new("").sizing(WidgetSizing::fixed(40)).widget_instance(),
			field("W", shape.width, |shape, value| shape.width = value.max(0.)),
			field("H", shape.height, |shape, value| shape.height = value.max(0.)),
		]));
	}

	let add = |kind: GuideKind, label: &str| {
		TextButton::new(label)
			.icon("Add")
			.tooltip_description("Adds a guide centered in the icon. Its X and Y are its center, from the icon's top-left corner.")
			.on_commit(edit_config(config, move |config, _: &()| {
				let shape = match kind {
					GuideKind::Circle => GuideShape {
						kind,
						x: reference / 2.,
						y: reference / 2.,
						width: reference * 20. / 24.,
						height: reference * 20. / 24.,
						..Default::default()
					},
					GuideKind::Rectangle | GuideKind::Path => GuideShape {
						kind,
						x: reference / 2.,
						y: reference / 2.,
						width: reference * 18. / 24.,
						height: reference * 18. / 24.,
						..Default::default()
					},
				};
				edit_shapes(config, &|shapes| shapes.push(shape.clone()));
			}))
			.widget_instance()
	};
	let mut buttons = vec![
		add(GuideKind::Circle, "Circle"),
		add(GuideKind::Rectangle, "Rectangle"),
		TextButton::new("SVG…")
			.icon("Add")
			.tooltip_label("Load Guides from SVG")
			.tooltip_description("Adds the outlines of an SVG file as guides, placed as they lie in the file with the file's size fitted to the icon's size.")
			.on_commit(|_| IngestMessage::ImportGuide.into())
			.widget_instance(),
	];
	if let Some(size) = guide_size {
		buttons.push(unrelated());
		buttons.push(
			TextButton::new("Use Shared")
				.tooltip_description("Drops this size's own guides, so it shows the shared ones scaled again.")
				.on_commit(edit_config(config, move |config, _: &()| config.guides.sizes.retain(|own| (own.size - size).abs() >= 0.01)))
				.widget_instance(),
		);
	}
	rows.push(LayoutGroup::row(buttons));
	rows
}

/// The document's palette and color variables, as the color picker offers them.
fn picker_swatches(document: &DocumentMessageHandler) -> Vec<crate::messages::layout::utility_types::widgets::input_widgets::ColorSwatch> {
	use crate::messages::layout::utility_types::widgets::input_widgets::ColorSwatch;
	let config = &document.icon_set;
	let palette = config.palette.iter().map(|swatch| ColorSwatch {
		name: swatch.name.clone(),
		color: swatch.color.clone(),
		group: "Palette".into(),
	});
	let variables = config.variables.iter().filter(|variable| variable.kind.is_color()).map(|variable| ColorSwatch {
		name: variable.name.clone(),
		color: variable.color.clone(),
		group: "Variable".into(),
	});
	palette.chain(variables).filter(|swatch| !swatch.color.trim().is_empty()).collect()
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
				.on_commit(move |_| {
					IconSetMessage::ApplyColor {
						color: stroke_color.clone(),
						stroke: true,
					}
					.into()
				})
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
	rows.push(LayoutGroup::row(vec![
		TextButton::new("Add Color").icon("Add").on_commit(|_| IconSetMessage::AddPaletteColor.into()).widget_instance(),
	]));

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
			DropdownInput::new(modes)
				.selected_index(Some(if theme.unmatched == UnmatchedColorMode::Keep { 0 } else { 1 }))
				.widget_instance(),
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

/// Every icon's guide shapes, in document space: each shape with the icon's top-left corner
pub fn guide_shapes_in_document(document: &DocumentMessageHandler) -> Vec<(DVec2, GuideShape)> {
	let guides = &document.icon_set.guides;
	if guides.shared.is_empty() && guides.sizes.iter().all(|size| size.shapes.is_empty()) {
		return Vec::new();
	}
	artboards(document)
		.into_iter()
		.flat_map(|artboard| {
			guides
				.shapes_for(artboard.size.x, document.icon_set.base_size)
				.into_iter()
				.map(move |shape| (artboard.location, shape))
		})
		.collect()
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

#[cfg(test)]
mod guide_svg_tests {
	use super::*;

	#[test]
	fn an_svg_circle_becomes_a_guide_where_it_lies_scaled_to_the_icon() {
		let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48"><circle cx="24" cy="24" r="20"/><rect x="4" y="4" width="10" height="10"/></svg>"#;
		let shapes = guide_shapes_from_svg(svg, 24.);
		assert_eq!(shapes.len(), 2);
		let circle = &shapes[0];
		assert_eq!(circle.kind, GuideKind::Path);
		assert!((circle.x - 12.).abs() < 1e-3 && (circle.y - 12.).abs() < 1e-3);
		assert!((circle.width - 20.).abs() < 1e-3);
		// The stored outline draws back where it was, in any icon's place
		let outline = circle.outline(DVec2::new(100., 0.)).unwrap();
		let bounds = kurbo::Shape::bounding_box(&outline);
		assert!((bounds.x0 - 102.).abs() < 1e-3 && (bounds.y1 - 22.).abs() < 1e-3);
		let square = shapes[1].outline(DVec2::ZERO).unwrap();
		assert!((kurbo::Shape::bounding_box(&square).width() - 5.).abs() < 1e-3);
	}

	#[test]
	fn guides_opened_for_drawing_come_back_where_they_were() {
		let circle = GuideShape {
			kind: GuideKind::Circle,
			x: 12.,
			y: 12.,
			width: 20.,
			height: 20.,
			..Default::default()
		};
		let rectangle = GuideShape {
			kind: GuideKind::Rectangle,
			x: 8.,
			y: 10.,
			width: 6.,
			height: 4.,
			..Default::default()
		};
		let svg = guide_drawing_svg(&[circle, rectangle], 24.);
		let shapes = guide_shapes_from_svg(&svg, 24.);
		assert_eq!(shapes.len(), 2);
		assert!((shapes[0].x - 12.).abs() < 1e-2 && (shapes[0].y - 12.).abs() < 1e-2 && (shapes[0].width - 20.).abs() < 1e-2);
		assert!((shapes[1].x - 8.).abs() < 1e-2 && (shapes[1].y - 10.).abs() < 1e-2 && (shapes[1].height - 4.).abs() < 1e-2);
		assert!(guide_drawing_svg(&[], 24.).is_empty());
	}

	#[test]
	fn a_file_without_shapes_gives_no_guides() {
		assert!(guide_shapes_from_svg(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"></svg>"#, 24.).is_empty());
		assert!(guide_shapes_from_svg("not an svg", 24.).is_empty());
	}
}
