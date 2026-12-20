//! Data model for the icon-set workflow: a document is one icon set, each icon is an artboard whose name is its base ID,
//! and generated size/theme variants are artboards named `{id}_{w}x{h}_{theme}` whose lineage is recorded here.

use glam::DVec2;
use graphene_std::Color;
use graphene_std::color::SRGBA8;
use std::collections::{HashMap, HashSet};

/// The key under which the icon-set configuration is persisted in the document's view settings.
pub const ICON_SET_VIEW_KEY: &str = "iconset::config";

/// Name prefix that marks a layer as an instance of a global (set-wide) layer.
pub const GLOBAL_LAYER_PREFIX: &str = "🌐 ";

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct IconSetConfig {
	/// The edge length of base icons, which are drawn at this size and from which smaller sizes are generated.
	pub base_size: f64,
	/// The name of the theme the base icons are drawn in.
	pub base_theme: String,
	/// The maximum number of icon families placed in one row before wrapping.
	pub icons_per_row: u32,
	/// The space between neighboring icon families.
	pub family_spacing: f64,
	/// The space between a family's size variants, stacked below their parent.
	pub variant_gap: f64,
	/// The extra space between theme blocks (bright above dark).
	pub theme_gap: f64,
	/// Additional sizes generated below each base icon, largest first.
	pub target_sizes: Vec<f64>,
	/// The themes variants are generated for. The first one listed that matches `base_theme` is the theme of the base icons.
	pub themes: Vec<ThemeRule>,
	/// How stroke weight follows geometry when scaling down: 1 scales strokes proportionally, 0 keeps the original weight.
	pub stroke_scaling: f64,
	/// The thinnest a stroke is allowed to become in a generated variant.
	pub min_stroke: f64,
	/// Rounds stroke weights in generated variants to whole or half pixels so small sizes stay crisp.
	pub pixel_snap: bool,
	/// The base icons in layout order, by artboard node ID.
	pub order: Vec<u64>,
	/// How each generated variant was made, so it can be regenerated and checked for manual edits.
	pub lineage: Vec<VariantRecord>,
	/// Reusable named values (colors, stroke widths, radii) bound to layers.
	pub variables: Vec<GlobalVariable>,
	/// The set's color palette.
	pub palette: Vec<PaletteColor>,
	/// Layers shared by every icon.
	pub global_layers: Vec<GlobalLayer>,
	pub keylines: KeylineSettings,
	/// Circles and rectangles drawn as hairlines in every icon, to snap to
	pub guides: GuideSettings,
	pub export: IconExportOptions,
	/// The grid preset applied to icons, in subdivisions per icon edge (e.g. 24 for a 24-unit grid).
	pub grid_units: u32,
	/// Named groups of icons, shown together in the Icon List, laid out together, and exported into their own folder.
	pub folders: Vec<IconFolder>,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct IconFolder {
	pub name: String,
	/// Base icons in this folder, by artboard node ID, in order. An icon is in at most one folder.
	pub icons: Vec<u64>,
	pub collapsed: bool,
}

impl IconSetConfig {
	/// The index of the folder holding this base icon.
	pub fn folder_of(&self, base: u64) -> Option<usize> {
		self.folders.iter().position(|folder| folder.icons.contains(&base))
	}

	/// Moves base icons into a folder (or out of every folder for `None`).
	pub fn move_to_folder(&mut self, bases: &[u64], folder: Option<usize>) {
		for existing in &mut self.folders {
			existing.icons.retain(|icon| !bases.contains(icon));
		}
		if let Some(folder) = folder.and_then(|index| self.folders.get_mut(index)) {
			folder.icons.extend_from_slice(bases);
		}
	}
}

impl Default for IconSetConfig {
	fn default() -> Self {
		Self {
			base_size: 64.,
			base_theme: "bright".into(),
			icons_per_row: 8,
			family_spacing: 32.,
			variant_gap: 16.,
			theme_gap: 64.,
			target_sizes: vec![32., 24.],
			themes: vec![ThemeRule::bright(), ThemeRule::dark()],
			stroke_scaling: 0.6,
			min_stroke: 1.,
			pixel_snap: true,
			order: Vec::new(),
			lineage: Vec::new(),
			variables: Vec::new(),
			palette: vec![
				PaletteColor::new("Ink", "#1b1b1f"),
				PaletteColor::new("Paper", "#ffffff"),
				PaletteColor::new("Accent", "#3d85e0"),
				PaletteColor::new("Danger", "#e0453d"),
			],
			global_layers: Vec::new(),
			keylines: KeylineSettings::default(),
			guides: GuideSettings::default(),
			export: IconExportOptions::default(),
			grid_units: 24,
			folders: Vec::new(),
		}
	}
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ThemeRule {
	pub name: String,
	/// The subtle backdrop drawn behind this theme's block so its icons stay visible in the editor.
	pub backdrop: String,
	/// Exact color replacements applied when converting into this theme from the base theme.
	pub color_map: Vec<ColorMapping>,
	pub unmatched: UnmatchedColorMode,
}

impl Default for ThemeRule {
	fn default() -> Self {
		Self::bright()
	}
}

impl ThemeRule {
	pub fn bright() -> Self {
		Self {
			name: "bright".into(),
			backdrop: "#2b2d33".into(),
			color_map: Vec::new(),
			unmatched: UnmatchedColorMode::Keep,
		}
	}

	pub fn dark() -> Self {
		Self {
			name: "dark".into(),
			backdrop: "#d9dce3".into(),
			color_map: vec![ColorMapping::new("#ffffff", "#1b1b1f")],
			unmatched: UnmatchedColorMode::InvertLightness,
		}
	}
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ColorMapping {
	pub from: String,
	pub to: String,
}

impl ColorMapping {
	pub fn new(from: &str, to: &str) -> Self {
		Self { from: from.into(), to: to.into() }
	}
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum UnmatchedColorMode {
	#[default]
	Keep,
	InvertLightness,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct VariantRecord {
	/// The variant's artboard node ID.
	pub variant: u64,
	/// The artboard node ID of the base icon it was generated from.
	pub base: u64,
	pub size: f64,
	pub theme: String,
	/// A summary of the rules it was generated with, shown as its lineage.
	pub rules: String,
	/// The content hash right after generation. A different current hash means the variant was edited by hand.
	pub hash: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum VariableKind {
	#[default]
	FillColor,
	StrokeColor,
	StrokeWidth,
	CornerRadius,
}

impl VariableKind {
	pub const ALL: [VariableKind; 4] = [VariableKind::FillColor, VariableKind::StrokeColor, VariableKind::StrokeWidth, VariableKind::CornerRadius];

	pub fn label(self) -> &'static str {
		match self {
			VariableKind::FillColor => "Fill color",
			VariableKind::StrokeColor => "Stroke color",
			VariableKind::StrokeWidth => "Stroke width",
			VariableKind::CornerRadius => "Corner radius",
		}
	}

	pub fn is_color(self) -> bool {
		matches!(self, VariableKind::FillColor | VariableKind::StrokeColor)
	}
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct GlobalVariable {
	pub name: String,
	pub kind: VariableKind,
	pub number: f64,
	pub color: String,
	/// The layers (by node ID) this variable drives.
	pub bindings: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaletteColor {
	pub name: String,
	pub color: String,
	/// Layers (by node ID) whose fill was picked as this color, and follows it
	#[serde(default)]
	pub fills: Vec<u64>,
	/// Layers (by node ID) whose stroke was picked as this color, and follows it
	#[serde(default)]
	pub strokes: Vec<u64>,
}

impl PaletteColor {
	pub fn new(name: &str, color: &str) -> Self {
		Self {
			name: name.into(),
			color: color.into(),
			fills: Vec::new(),
			strokes: Vec::new(),
		}
	}
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GlobalLayer {
	pub name: String,
	/// The shared content node every instance draws.
	pub source: u64,
	/// The per-icon layer nodes that draw the shared content.
	pub instances: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct KeylineSettings {
	pub visible: bool,
	pub circle: bool,
	pub square: bool,
	pub tall_rectangle: bool,
	pub wide_rectangle: bool,
	pub diagonals: bool,
	/// The padding around the keyline shapes, as a fraction of the icon size.
	pub padding: f64,
}

impl Default for KeylineSettings {
	fn default() -> Self {
		Self {
			visible: false,
			circle: true,
			square: true,
			tall_rectangle: true,
			wide_rectangle: true,
			diagonals: true,
			padding: 2. / 24.,
		}
	}
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum GuideKind {
	#[default]
	Circle,
	Rectangle,
	/// Any outline, loaded from an SVG file
	Path,
}

/// A guide circle (or ellipse), rectangle or loaded outline, by its center and size, in pixels from the icon's top-left corner
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct GuideShape {
	pub kind: GuideKind,
	pub x: f64,
	pub y: f64,
	pub width: f64,
	pub height: f64,
	/// A loaded outline's SVG path data, fitted into a box from 0 to 1 that's stretched over the shape's size
	#[serde(skip_serializing_if = "String::is_empty")]
	pub path: String,
}

impl Default for GuideShape {
	fn default() -> Self {
		Self {
			kind: GuideKind::Circle,
			x: 12.,
			y: 12.,
			width: 20.,
			height: 20.,
			path: String::new(),
		}
	}
}

impl GuideShape {
	/// The shape's outline in document space, for an icon whose top-left corner is at `origin`
	pub fn outline(&self, origin: DVec2) -> Option<kurbo::BezPath> {
		use kurbo::Shape;
		let center = origin + DVec2::new(self.x, self.y);
		let half = DVec2::new(self.width, self.height).abs() / 2.;
		if !(center.is_finite() && half.is_finite()) || half.max_element() <= 0. {
			return None;
		}
		let (min, max) = (center - half, center + half);
		match self.kind {
			GuideKind::Circle if half.min_element() > 0. => Some(kurbo::Ellipse::new((center.x, center.y), (half.x, half.y), 0.).to_path(1e-3)),
			GuideKind::Rectangle if half.min_element() > 0. => Some(kurbo::Rect::new(min.x, min.y, max.x, max.y).to_path(1e-3)),
			GuideKind::Path => {
				let mut path = kurbo::BezPath::from_svg(&self.path).ok()?;
				path.apply_affine(kurbo::Affine::new([max.x - min.x, 0., 0., max.y - min.y, min.x, min.y]));
				Some(path)
			}
			_ => None,
		}
	}

	/// A guide following an outline, which is fitted into the unit box it's stored in and placed where it lies
	pub fn from_outline(outline: &kurbo::BezPath) -> Option<Self> {
		use kurbo::Shape;
		let bounds = outline.bounding_box();
		if !(bounds.width().is_finite() && bounds.height().is_finite()) || bounds.width().max(bounds.height()) <= 0. {
			return None;
		}
		let (width, height) = (bounds.width().max(1e-9), bounds.height().max(1e-9));
		let mut unit = outline.clone();
		unit.apply_affine(kurbo::Affine::new([1. / width, 0., 0., 1. / height, -bounds.x0 / width, -bounds.y0 / height]));
		// Written with rounded numbers to keep the stored text short, far finer than any guide is looked at
		let number = |value: f64| format!("{}", (value * 1e5).round() / 1e5);
		let point = |point: kurbo::Point| format!("{} {}", number(point.x), number(point.y));
		let path = unit
			.elements()
			.iter()
			.map(|element| match *element {
				kurbo::PathEl::MoveTo(p) => format!("M{}", point(p)),
				kurbo::PathEl::LineTo(p) => format!("L{}", point(p)),
				kurbo::PathEl::QuadTo(p1, p2) => format!("Q{} {}", point(p1), point(p2)),
				kurbo::PathEl::CurveTo(p1, p2, p3) => format!("C{} {} {}", point(p1), point(p2), point(p3)),
				kurbo::PathEl::ClosePath => "Z".to_string(),
			})
			.collect::<Vec<_>>()
			.join(" ");
		Some(Self {
			kind: GuideKind::Path,
			x: bounds.center().x,
			y: bounds.center().y,
			width: bounds.width(),
			height: bounds.height(),
			path,
		})
	}

	pub fn scaled(self, factor: f64) -> Self {
		Self {
			x: self.x * factor,
			y: self.y * factor,
			width: self.width * factor,
			height: self.height * factor,
			..self
		}
	}
}

/// The guides of one icon size, which it draws instead of the shared ones
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SizeGuides {
	pub size: f64,
	pub shapes: Vec<GuideShape>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct GuideSettings {
	pub visible: bool,
	pub snap: bool,
	/// Drawn over the artwork, or else behind it (hidden wherever a shape covers it)
	pub in_front: bool,
	/// Drawn at the base icon size and scaled to every other size that has no guides of its own
	pub shared: Vec<GuideShape>,
	pub sizes: Vec<SizeGuides>,
}

impl Default for GuideSettings {
	fn default() -> Self {
		Self {
			visible: true,
			snap: true,
			in_front: false,
			shared: Vec::new(),
			sizes: Vec::new(),
		}
	}
}

impl GuideSettings {
	/// The guides a given size has of its own
	pub fn own(&self, size: f64) -> Option<&SizeGuides> {
		self.sizes.iter().find(|guides| (guides.size - size).abs() < 0.01)
	}

	/// The guides an icon of this size shows, in its own pixels: its own set, or else the shared set scaled from the base size
	pub fn shapes_for(&self, size: f64, base_size: f64) -> Vec<GuideShape> {
		match self.own(size) {
			Some(own) => own.shapes.clone(),
			None => {
				let factor = if base_size > 0. { size / base_size } else { 1. };
				self.shared.iter().map(|shape| shape.clone().scaled(factor)).collect()
			}
		}
	}
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CombinedExport {
	#[default]
	PerIcon,
	Sprite,
	Sheet,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct IconExportOptions {
	pub mode: CombinedExport,
	pub optimize: bool,
	pub strokes_to_fills: bool,
	pub omit_dimensions: bool,
	/// Decimal places kept in coordinates, or `None` to keep full precision.
	pub round_decimals: Option<u32>,
	pub png: bool,
	pub webp: bool,
	/// The scale factor for raster previews.
	pub raster_scale: f64,
	pub include_base_suffix: bool,
}

impl Default for IconExportOptions {
	fn default() -> Self {
		Self {
			mode: CombinedExport::PerIcon,
			optimize: true,
			strokes_to_fills: false,
			omit_dimensions: true,
			round_decimals: Some(2),
			png: false,
			webp: false,
			raster_scale: 1.,
			include_base_suffix: true,
		}
	}
}

// ==============
// Naming and IDs
// ==============

/// The ID of a generated variant, such as `home_32x32_dark`.
pub fn variant_id(base_id: &str, size: f64, theme: &str) -> String {
	let size = format_number(size);
	format!("{base_id}_{size}x{size}_{theme}")
}

/// Splits a variant ID such as `home_32x32_dark` into its base ID, size and theme.
pub fn parse_variant_id(id: &str) -> Option<(String, f64, String)> {
	let (rest, theme) = id.rsplit_once('_')?;
	let (base, size) = rest.rsplit_once('_')?;
	let (width, height) = size.split_once('x')?;
	if width != height || base.is_empty() || theme.is_empty() {
		return None;
	}
	Some((base.to_string(), width.parse().ok()?, theme.to_string()))
}

/// Turns arbitrary text into a safe icon ID made of lowercase letters, digits, dashes and underscores.
pub fn sanitize_id(text: &str) -> String {
	let mut id: String = text
		.trim()
		.chars()
		.map(|c| match c {
			'a'..='z' | '0'..='9' | '-' | '_' => c,
			'A'..='Z' => c.to_ascii_lowercase(),
			_ => '-',
		})
		.collect();
	while id.contains("--") {
		id = id.replace("--", "-");
	}
	let id = id.trim_matches('-').to_string();
	if id.is_empty() { "icon".into() } else { id }
}

pub fn format_number(value: f64) -> String {
	if (value - value.round()).abs() < 1e-9 { format!("{}", value.round() as i64) } else { format!("{value}") }
}

/// Every ID that occurs more than once.
pub fn duplicate_ids<'a>(ids: impl Iterator<Item = &'a str>) -> HashSet<String> {
	let mut seen = HashSet::new();
	let mut duplicates = HashSet::new();
	for id in ids {
		if !seen.insert(id) {
			duplicates.insert(id.to_string());
		}
	}
	duplicates
}

// ======
// Colors
// ======

pub fn color_from_hex(hex: &str) -> Option<Color> {
	SRGBA8::from_hex_str(hex).map(Color::from)
}

pub fn color_to_hex(color: Color) -> String {
	SRGBA8::from(color).to_css_hex()
}

pub fn same_color(a: Color, b: Color) -> bool {
	let (a, b) = (SRGBA8::from(a), SRGBA8::from(b));
	a.red.abs_diff(b.red) <= 2 && a.green.abs_diff(b.green) <= 2 && a.blue.abs_diff(b.blue) <= 2 && a.alpha.abs_diff(b.alpha) <= 2
}

/// Converts a color from one theme into another using the target theme's rules (or the inverse of the source theme's rules).
pub fn transition_color(color: Color, from: &ThemeRule, to: &ThemeRule, base_theme: &str) -> Color {
	if from.name == to.name {
		return color;
	}

	// Going from the base theme: apply the target's map. Going back to the base theme: apply the source's map in reverse.
	let mappings: Vec<(Color, Color)> = if from.name == base_theme {
		to.color_map.iter().filter_map(|m| Some((color_from_hex(&m.from)?, color_from_hex(&m.to)?))).collect()
	} else if to.name == base_theme {
		from.color_map.iter().filter_map(|m| Some((color_from_hex(&m.to)?, color_from_hex(&m.from)?))).collect()
	} else {
		// Between two non-base themes: undo the source, then apply the target
		let back = transition_color(color, from, &ThemeRule { name: base_theme.into(), ..ThemeRule::bright() }, base_theme);
		return transition_color(back, &ThemeRule { name: base_theme.into(), ..ThemeRule::bright() }, to, base_theme);
	};

	if let Some((_, replacement)) = mappings.iter().find(|(source, _)| same_color(*source, color)) {
		return *replacement;
	}

	let mode = if from.name == base_theme { to.unmatched } else { from.unmatched };
	match mode {
		UnmatchedColorMode::Keep => color,
		UnmatchedColorMode::InvertLightness => {
			let [hue, saturation, lightness, alpha] = color.to_hsla();
			Color::from_hsla(hue, saturation, 1. - lightness, alpha)
		}
	}
}

// ==========
// Stroke rules
// ==========

/// The stroke weight a variant should end up with (in its own pixels) after scaling the base geometry by `scale`.
pub fn scaled_stroke_weight(weight: f64, scale: f64, config: &IconSetConfig) -> f64 {
	if weight <= 0. {
		return weight;
	}
	let mut result = weight * scale.powf(config.stroke_scaling.clamp(0., 1.));
	if config.pixel_snap {
		result = (result * 2.).round() / 2.;
	}
	result.max(config.min_stroke.min(weight))
}

// ======
// Layout
// ======

/// One placed artboard: its node ID, its top-left corner, and its edge length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
	pub artboard: u64,
	pub location: DVec2,
	pub size: f64,
}

/// A family is a base icon plus its variants, keyed by `(size, theme)`.
pub struct Family {
	pub base: u64,
	/// The base artboard's size
	pub size: DVec2,
	pub variants: HashMap<(i64, String), u64>,
}

fn size_key(size: f64) -> i64 {
	(size * 1000.).round() as i64
}

/// The theme blocks in display order: bright themes before dark ones, the base theme first.
pub fn theme_order(config: &IconSetConfig) -> Vec<String> {
	let mut names: Vec<String> = config.themes.iter().map(|t| t.name.clone()).collect();
	if !names.contains(&config.base_theme) {
		names.insert(0, config.base_theme.clone());
	}
	names.sort_by_key(|name| (name != &config.base_theme, name.contains("dark")));
	names
}

/// All sizes in a family, largest first, starting with the base size.
pub fn family_sizes(config: &IconSetConfig) -> Vec<f64> {
	let mut sizes = vec![config.base_size];
	for &size in &config.target_sizes {
		if size > 0. && !sizes.iter().any(|&existing| (existing - size).abs() < 1e-6) {
			sizes.push(size);
		}
	}
	sizes.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
	sizes
}

/// Places every family so families wrap by row without being split, smaller sizes sit below their parent, theme blocks stack
/// bright above dark with the same size order, and corresponding icons share a column across sizes and themes.
pub fn compute_layout(config: &IconSetConfig, families: &[Family]) -> Vec<Placement> {
	layout_geometry(config, families).0
}

/// Places every family's artboards and returns the backdrop rectangle (top-left, size) of each theme block.
///
/// Each family takes its base artboard's own width and height (at least the base size), so an artboard of another size,
/// like the 1920×1080 one a new document starts with, doesn't overlap its neighbors. Rows hold `icons_per_row` families
/// and are as tall as their tallest family; a family is never split across rows or columns.
fn layout_geometry(config: &IconSetConfig, families: &[Family]) -> (Vec<Placement>, Vec<(String, DVec2, DVec2)>) {
	let sizes = family_sizes(config);
	let themes = theme_order(config);
	let per_row = config.icons_per_row.max(1) as usize;
	let spacing = config.family_spacing;

	// The base slot of a family is as big as its base artboard; the smaller sizes stack below it
	let base_slot = |family: &Family| DVec2::new(family.size.x.max(config.base_size), family.size.y.max(config.base_size));
	let is_base_size = |size: f64| (size - config.base_size).abs() < 1e-6;
	let slot_height = |family: &Family, size: f64| if is_base_size(size) { base_slot(family).y } else { size };
	let family_height = |family: &Family| sizes.iter().map(|&size| slot_height(family, size)).sum::<f64>() + config.variant_gap * sizes.len().saturating_sub(1) as f64;

	// Row tops within a theme block, and each family's left edge
	let mut lefts = Vec::with_capacity(families.len());
	let mut row_tops = Vec::new();
	let mut block_height: f64 = 0.;
	let mut block_width: f64 = 0.;
	for row in families.chunks(per_row) {
		row_tops.push(block_height);
		let mut left = 0.;
		for family in row {
			lefts.push(left);
			left += base_slot(family).x + spacing;
		}
		block_width = block_width.max(left - spacing);
		block_height += row.iter().map(family_height).fold(0., f64::max) + spacing;
	}
	let block_height = (block_height - spacing).max(0.);
	let block_pitch = block_height + spacing + config.theme_gap;

	let mut placements = Vec::new();
	let mut blocks = Vec::new();
	for (theme_index, theme) in themes.iter().enumerate() {
		let block_top = theme_index as f64 * block_pitch;
		let pad = spacing / 2.;
		blocks.push((theme.clone(), DVec2::new(-pad, block_top - pad), DVec2::new(block_width + pad * 2., block_height + pad * 2.)));

		for (index, family) in families.iter().enumerate() {
			let slot = base_slot(family);
			let left = lefts[index];
			let mut top = block_top + row_tops[index / per_row];

			for &size in &sizes {
				let is_base = theme == &config.base_theme && is_base_size(size);
				let artboard = if is_base { Some(family.base) } else { family.variants.get(&(size_key(size), theme.clone())).copied() };
				if let Some(artboard) = artboard {
					// Center each size in the family's column so the column stays aligned
					let location = DVec2::new(left + ((slot.x - size) / 2.).round(), top);
					placements.push(Placement { artboard, location, size });
				}
				top += slot_height(family, size) + config.variant_gap;
			}
		}
	}
	(placements, blocks)
}

/// The backdrop rectangle (top-left, size) behind each theme block, for the theme visibility overlay.
pub fn theme_blocks(config: &IconSetConfig, families: &[Family]) -> Vec<(String, DVec2, DVec2)> {
	layout_geometry(config, families).1
}

pub fn size_matches(a: f64, b: f64) -> bool {
	size_key(a) == size_key(b)
}

pub fn family_key(size: f64, theme: &str) -> (i64, String) {
	(size_key(size), theme.to_string())
}

// =========
// Icon sheets
// =========

/// The icon sizes a sheet's grid cell is rounded up to.
const SHEET_CELL_SIZES: [f64; 13] = [8., 12., 16., 20., 24., 32., 40., 48., 64., 96., 128., 256., 512.];

/// An SVG holding many icons side by side, as drawing programs and icon tools write them, split into its icons.
#[derive(Clone, Debug, PartialEq)]
pub struct IconSheet {
	/// The edge length of one icon's cell in the sheet's own units
	pub cell: f64,
	pub icons: Vec<SheetIcon>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SheetIcon {
	pub name: String,
	/// The path before the name in a label like `command/Add.svg`, which becomes the icon's folder
	pub folder: Option<String>,
	/// The sheet's namespace declarations, its definitions (gradients, swatches) and the icon's group moved to the origin
	namespaces: String,
	content: String,
}

impl SheetIcon {
	/// A standalone SVG of this icon whose `cell`-sized cell fills `size` × `size` pixels.
	pub fn svg(&self, cell: f64, size: f64) -> String {
		format!(
			r#"<svg {} width="{size}" height="{size}" viewBox="0 0 {cell} {cell}">{}</svg>"#,
			self.namespaces, self.content
		)
	}
}

fn escape_attribute(value: &str) -> String {
	value.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

/// The offset of a `translate(x[,y])` transform, `None` for any other transform. A missing transform is no offset.
fn translate_offset(transform: Option<&str>) -> Option<DVec2> {
	let Some(transform) = transform.map(str::trim).filter(|transform| !transform.is_empty()) else {
		return Some(DVec2::ZERO);
	};
	let arguments = transform.strip_prefix("translate")?.trim_start().strip_prefix('(')?.strip_suffix(')')?;
	let numbers: Vec<f64> = arguments.split(|c: char| c == ',' || c.is_whitespace()).filter(|part| !part.is_empty()).map(str::parse).collect::<Result<_, _>>().ok()?;
	match numbers.as_slice() {
		[x] => Some(DVec2::new(*x, 0.)),
		[x, y] => Some(DVec2::new(*x, *y)),
		_ => None,
	}
}

fn sheet_icon_name(group: roxmltree::Node, index: usize) -> String {
	const INKSCAPE: &str = "http://www.inkscape.org/namespaces/inkscape";
	let raw = group.attribute((INKSCAPE, "label")).or_else(|| group.attribute("id")).unwrap_or_default();
	let raw = raw.trim();
	let raw = raw.strip_suffix(".svg").unwrap_or(raw);
	let name: String = raw.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' || c == '/' { c } else { '-' }).collect();
	let name = name.trim_matches(|c| c == '-' || c == '/').to_string();
	if name.is_empty() { format!("icon-{}", index + 1) } else { name }
}

/// Splits an icon sheet into its icons, or `None` if the SVG doesn't look like one.
///
/// A sheet is an SVG with a group (or the root) holding at least three groups that are each only moved into place
/// (`translate`), lie at least one cell apart, and are icon sized. Each of those groups becomes an icon, named after its
/// label or ID. Shapes outside them, like a sheet's backdrop, frames and captions, are left out.
pub fn split_icon_sheet(svg: &str) -> Option<IconSheet> {
	const SHAPES: [&str; 8] = ["path", "rect", "circle", "ellipse", "line", "polyline", "polygon", "use"];

	let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
	let document = roxmltree::Document::parse_with_options(svg, options).ok()?;
	let root = document.root_element();
	if root.tag_name().name() != "svg" {
		return None;
	}

	let is_icon_group = |node: &roxmltree::Node| {
		node.is_element()
			&& node.tag_name().name() == "g"
			&& translate_offset(node.attribute("transform")).is_some()
			&& node.descendants().any(|descendant| SHAPES.contains(&descendant.tag_name().name()))
	};

	// The element holding the most icon groups directly
	let parent = document
		.descendants()
		.filter(|node| node.is_element() && matches!(node.tag_name().name(), "svg" | "g"))
		.max_by_key(|node| node.children().filter(is_icon_group).count())?;
	let groups: Vec<roxmltree::Node> = parent.children().filter(is_icon_group).collect();
	if groups.len() < 3 {
		return None;
	}

	// Everything an icon may refer to: the namespaces and the sheet's definitions
	let mut namespaces = String::new();
	for namespace in root.namespaces() {
		match namespace.name() {
			Some(prefix) => namespaces.push_str(&format!(r#"xmlns:{prefix}="{}" "#, escape_attribute(namespace.uri()))),
			None => namespaces.push_str(&format!(r#"xmlns="{}" "#, escape_attribute(namespace.uri()))),
		}
	}
	if !root.namespaces().any(|namespace| namespace.name().is_none()) {
		namespaces.push_str(r#"xmlns="http://www.w3.org/2000/svg" "#);
	}
	let namespaces = namespaces.trim_end().to_string();
	let definitions: String = root.children().filter(|node| node.is_element() && node.tag_name().name() == "defs").map(|node| &svg[node.range()]).collect();

	struct Candidate {
		name: String,
		offset: DVec2,
		content: String,
		extent: f64,
	}
	let mut candidates = Vec::new();
	for (index, group) in groups.iter().enumerate() {
		let offset = translate_offset(group.attribute("transform")).unwrap_or_default();

		// The group without its placement (and without preview-only filters), so it sits at the icon's origin
		let attributes: String = group
			.attributes()
			.filter(|attribute| attribute.namespace().is_none() && !matches!(attribute.name(), "transform" | "filter" | "id"))
			.map(|attribute| format!(r#" {}="{}""#, attribute.name(), escape_attribute(attribute.value())))
			.collect();
		let inner = match (group.first_child(), group.last_child()) {
			(Some(first), Some(last)) => &svg[first.range().start..last.range().end],
			_ => "",
		};
		let content = format!("{definitions}<g{attributes}>{inner}</g>");

		// Measure the artwork to find how big a cell it fills
		let probe = format!(r#"<svg {namespaces} width="1024" height="1024" viewBox="0 0 1024 1024">{content}</svg>"#);
		let Ok(tree) = usvg::Tree::from_str(&probe, &usvg::Options::default()) else { continue };
		let bounds = tree.root().abs_bounding_box();
		let extent = bounds.right().max(bounds.bottom()) as f64;
		if !tree.root().has_children() || extent <= 0. {
			continue;
		}

		candidates.push(Candidate {
			name: sheet_icon_name(*group, index),
			offset,
			content,
			extent,
		});
	}
	if candidates.len() < 3 {
		return None;
	}

	// The cell size most icons fit in
	let mut counts: Vec<(f64, usize)> = SHEET_CELL_SIZES.iter().map(|&size| (size, 0)).collect();
	for candidate in &candidates {
		let entry = counts.iter_mut().find(|(size, _)| *size + 0.01 >= candidate.extent)?;
		entry.1 += 1;
	}
	let cell = counts.iter().max_by(|a, b| a.1.cmp(&b.1).then(a.0.total_cmp(&b.0)))?.0;

	// Icons of a sheet don't overlap: their origins are at least about a cell apart
	for (index, a) in candidates.iter().enumerate() {
		for b in &candidates[index + 1..] {
			let gap = (a.offset - b.offset).abs();
			if gap.x.max(gap.y) < cell * 0.9 {
				return None;
			}
		}
	}

	// Names are the last part of a path-like label, or the whole path when that part repeats
	let last_part = |name: &str| name.rsplit('/').next().unwrap_or(name).to_string();
	let mut seen: HashMap<String, usize> = HashMap::new();
	for candidate in &candidates {
		*seen.entry(last_part(&candidate.name)).or_default() += 1;
	}
	let mut used = HashSet::new();
	let icons = candidates
		.into_iter()
		.map(|candidate| {
			let short = last_part(&candidate.name);
			let base = if seen.get(&short).copied().unwrap_or_default() > 1 { candidate.name.replace('/', "-") } else { short };
			let mut name = base.clone();
			let mut number = 2;
			while !used.insert(name.clone()) {
				name = format!("{base}-{number}");
				number += 1;
			}
			SheetIcon {
				name,
				folder: candidate.name.rsplit_once('/').map(|(folder, _)| folder.to_string()),
				namespaces: namespaces.clone(),
				content: candidate.content,
			}
		})
		.collect();

	Some(IconSheet { cell, icons })
}

// =========
// SVG output
// =========

/// Cleans a rendered icon SVG: drops editor-only markup, keeps a consistent `viewBox`, optionally omits `width`/`height`,
/// and optionally rounds coordinates.
pub fn clean_svg(svg: &str, size: DVec2, options: &IconExportOptions) -> String {
	let mut svg = svg.to_string();

	// Remove editor namespaces and attributes
	for pattern in [" xmlns:graphite=\"", " data-graphite"] {
		while let Some(start) = svg.find(pattern) {
			let Some(value_start) = svg[start..].find('"').map(|offset| start + offset + 1) else { break };
			let Some(value_end) = svg[value_start..].find('"').map(|offset| value_start + offset + 1) else { break };
			svg.replace_range(start..value_end, "");
		}
	}
	while let Some(start) = svg.find(" graphite:") {
		let Some(value_start) = svg[start..].find('"').map(|offset| start + offset + 1) else { break };
		let Some(value_end) = svg[value_start..].find('"').map(|offset| value_start + offset + 1) else { break };
		svg.replace_range(start..value_end, "");
	}

	// Rewrite the root element with a predictable set of attributes
	if let Some(root_start) = svg.find("<svg")
		&& let Some(root_end) = svg[root_start..].find('>').map(|offset| root_start + offset)
	{
		let (width, height) = (format_number(size.x), format_number(size.y));
		let dimensions = if options.omit_dimensions { String::new() } else { format!(" width=\"{width}\" height=\"{height}\"") };
		let root = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {height}\"{dimensions}");
		let self_closing = svg[..root_end].ends_with('/');
		let root = if self_closing { format!("{root}/") } else { root };
		svg.replace_range(root_start..root_end, &root);
	}

	if options.optimize {
		svg = svg.lines().map(str::trim).collect::<Vec<_>>().join("");
		svg = svg.replace("<defs></defs>", "").replace("<defs/>", "").replace("<g></g>", "");
	}

	if let Some(decimals) = options.round_decimals {
		svg = round_numbers_in_attributes(&svg, decimals);
	}

	svg
}

/// Rounds the numbers inside numeric attribute values (path data, coordinates, transforms) to the given decimal places.
/// IDs, classes, links, colors and keywords are left as they are.
pub fn round_numbers_in_attributes(svg: &str, decimals: u32) -> String {
	const TEXT_ATTRIBUTES: [&str; 8] = ["id", "class", "href", "xlink:href", "font-family", "style", "lang", "xml:space"];
	let factor = 10_f64.powi(decimals as i32);
	let chars: Vec<char> = svg.chars().collect();
	let mut output = String::with_capacity(svg.len());
	let mut index = 0;
	// Whether we're inside a quoted attribute value, and whether its numbers are rounded
	let mut in_value = false;
	let mut numeric = false;

	let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == ':';

	while index < chars.len() {
		let c = chars[index];

		if c == '"' {
			if !in_value {
				// The attribute's name is the word before `=`
				let before: String = output.trim_end().trim_end_matches('=').trim_end().chars().rev().take_while(|&c| is_word(c)).collect();
				let name: String = before.chars().rev().collect();
				numeric = !TEXT_ATTRIBUTES.contains(&name.as_str()) && !name.starts_with("data-") && !name.starts_with("xmlns");
			}
			in_value = !in_value;
			output.push(c);
			index += 1;
			continue;
		}

		if !in_value || !numeric {
			output.push(c);
			index += 1;
			continue;
		}

		// A color or reference like `#a1b2c3` or `url(#clip1)`
		if c == '#' {
			while index < chars.len() && (chars[index] == '#' || chars[index].is_ascii_alphanumeric() || chars[index] == '_' || chars[index] == '-') {
				output.push(chars[index]);
				index += 1;
			}
			continue;
		}

		// A path command (one letter) or a keyword like `matrix`, `none` or `evenodd`
		if c.is_ascii_alphabetic() {
			while index < chars.len() && chars[index].is_ascii_alphabetic() {
				output.push(chars[index]);
				index += 1;
			}
			continue;
		}

		let starts_number = c.is_ascii_digit() || ((c == '-' || c == '+' || c == '.') && chars.get(index + 1).is_some_and(|next| next.is_ascii_digit() || (*next == '.' && c != '.')));
		if !starts_number {
			output.push(c);
			index += 1;
			continue;
		}

		let start = index;
		index += 1;
		let mut seen_dot = c == '.';
		while index < chars.len() {
			let next = chars[index];
			if next.is_ascii_digit() {
				index += 1;
			} else if next == '.' && !seen_dot && chars.get(index + 1).is_some_and(char::is_ascii_digit) {
				// A second dot starts the next number (as in `1.5.5`)
				seen_dot = true;
				index += 1;
			} else if (next == 'e' || next == 'E') && chars.get(index + 1).is_some_and(|after| after.is_ascii_digit() || ((*after == '-' || *after == '+') && chars.get(index + 2).is_some_and(char::is_ascii_digit))) {
				index += 2;
				while index < chars.len() && chars[index].is_ascii_digit() {
					index += 1;
				}
				break;
			} else {
				break;
			}
		}

		let text: String = chars[start..index].iter().collect();
		match text.parse::<f64>() {
			Ok(value) => {
				let rounded = (value * factor).round() / factor;
				let mut formatted = format!("{rounded}");
				if formatted == "-0" {
					formatted = "0".into();
				}
				// Keep numbers apart where the source relied on a leading minus or dot to separate them
				let last = output.chars().last().unwrap_or(' ');
				if (last.is_ascii_digit() || last == '.') && !formatted.starts_with('-') {
					output.push(' ');
				}
				output.push_str(&formatted);
			}
			Err(_) => output.push_str(&text),
		}
	}

	output
}

/// The markup inside an SVG's root element.
pub fn svg_inner(svg: &str) -> &str {
	let Some(root_start) = svg.find("<svg") else { return svg };
	let Some(open_end) = svg[root_start..].find('>').map(|offset| root_start + offset + 1) else { return "" };
	if svg[..open_end].ends_with("/>") {
		return "";
	}
	let close = svg.rfind("</svg>").unwrap_or(svg.len());
	if close < open_end { "" } else { &svg[open_end..close] }
}

/// Prefixes every `id` in a fragment (and the references to them) so fragments can be combined without collisions.
pub fn prefix_ids(fragment: &str, prefix: &str) -> String {
	let mut ids = Vec::new();
	let mut search = fragment;
	while let Some(position) = search.find(" id=\"") {
		let rest = &search[position + 5..];
		if let Some(end) = rest.find('"') {
			ids.push(rest[..end].to_string());
			search = &rest[end..];
		} else {
			break;
		}
	}

	let mut result = fragment.to_string();
	for id in ids {
		let new_id = format!("{prefix}-{id}");
		result = result
			.replace(&format!(" id=\"{id}\""), &format!(" id=\"{new_id}\""))
			.replace(&format!("url(#{id})"), &format!("url(#{new_id})"))
			.replace(&format!("href=\"#{id}\""), &format!("href=\"#{new_id}\""));
	}
	result
}

/// Combines icons into an SVG sprite of `<symbol>` elements keyed by icon ID.
pub fn build_sprite(icons: &[(String, String, DVec2)]) -> String {
	let mut sprite = String::from("<svg xmlns=\"http://www.w3.org/2000/svg\" style=\"display:none\">");
	for (id, svg, size) in icons {
		let inner = prefix_ids(svg_inner(svg), id);
		sprite.push_str(&format!(
			"<symbol id=\"{id}\" viewBox=\"0 0 {} {}\">{inner}</symbol>",
			format_number(size.x),
			format_number(size.y)
		));
	}
	sprite.push_str("</svg>");
	sprite
}

/// Lays icons out as one SVG sheet at their positions in the document.
pub fn build_sheet(icons: &[(String, String, DVec2, DVec2)], backdrops: &[(String, DVec2, DVec2)]) -> String {
	let min = icons.iter().map(|(_, _, location, _)| *location).chain(backdrops.iter().map(|(_, location, _)| *location)).reduce(DVec2::min).unwrap_or_default();
	let max = icons
		.iter()
		.map(|(_, _, location, size)| *location + *size)
		.chain(backdrops.iter().map(|(_, location, size)| *location + *size))
		.reduce(DVec2::max)
		.unwrap_or_default();
	let size = max - min;

	let mut sheet = format!(
		"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {} {}\">",
		format_number(size.x.ceil()),
		format_number(size.y.ceil())
	);
	for (color, location, block_size) in backdrops {
		let at = *location - min;
		sheet.push_str(&format!(
			"<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"8\" fill=\"{color}\"/>",
			format_number(at.x),
			format_number(at.y),
			format_number(block_size.x),
			format_number(block_size.y)
		));
	}
	for (id, svg, location, _) in icons {
		let at = *location - min;
		let inner = prefix_ids(svg_inner(svg), id);
		sheet.push_str(&format!("<g id=\"{id}\" transform=\"translate({} {})\">{inner}</g>", format_number(at.x), format_number(at.y)));
	}
	sheet.push_str("</svg>");
	sheet
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn variant_ids_round_trip() {
		let id = variant_id("home", 32., "dark");
		assert_eq!(id, "home_32x32_dark");
		assert_eq!(parse_variant_id(&id), Some(("home".into(), 32., "dark".into())));
		assert_eq!(parse_variant_id("arrow_left_24x24_bright"), Some(("arrow_left".into(), 24., "bright".into())));
		assert_eq!(parse_variant_id("home"), None);
	}

	#[test]
	fn sanitizes_ids() {
		assert_eq!(sanitize_id("  Arrow Left! "), "arrow-left");
		assert_eq!(sanitize_id(""), "icon");
	}

	#[test]
	fn finds_duplicates() {
		let duplicates = duplicate_ids(["a", "b", "a"].into_iter());
		assert!(duplicates.contains("a") && !duplicates.contains("b"));
	}

	#[test]
	fn rounds_numbers_but_not_colors() {
		let rounded = round_numbers_in_attributes(r##"<path d="M1.23456 2.5L-3.333.5" fill="#112233" id="a1"/>"##, 2);
		assert_eq!(rounded, r##"<path d="M1.23 2.5L-3.33 0.5" fill="#112233" id="a1"/>"##);

		let rounded = round_numbers_in_attributes(r##"<g transform="matrix(1.00001 0 0 1 4.5555 1e-7)" clip-path="url(#c1)" class="x2"/>"##, 2);
		assert_eq!(rounded, r##"<g transform="matrix(1 0 0 1 4.56 0)" clip-path="url(#c1)" class="x2"/>"##);
	}

	#[test]
	fn cleans_root() {
		let options = IconExportOptions::default();
		let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:graphite="https://graphite.art" width="64" height="64" viewBox="0 0 64 64"><rect width="10" height="10"/></svg>"#;
		let cleaned = clean_svg(svg, DVec2::splat(64.), &options);
		assert_eq!(cleaned, r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="10" height="10"/></svg>"#);
	}

	#[test]
	fn lays_out_families_without_splitting() {
		let config = IconSetConfig {
			icons_per_row: 2,
			target_sizes: vec![32.],
			..Default::default()
		};
		let families: Vec<Family> = (0..3)
			.map(|index| Family {
				base: index * 10,
				size: DVec2::splat(64.),
				variants: HashMap::from([(family_key(32., "bright"), index * 10 + 1), (family_key(64., "dark"), index * 10 + 2), (family_key(32., "dark"), index * 10 + 3)]),
			})
			.collect();
		let placements = compute_layout(&config, &families);
		assert_eq!(placements.len(), 12);

		let place = |id: u64| placements.iter().find(|p| p.artboard == id).unwrap().location;
		// The 32 px variant sits below its 64 px parent, centered in the same column
		assert_eq!(place(1), DVec2::new(16., 64. + 16.));
		// The third family wraps to the next row as a whole
		assert_eq!(place(20).x, 0.);
		assert!(place(20).y > place(1).y);
		// The dark block is below the bright block, column-aligned
		assert_eq!(place(2).x, place(0).x);
		assert!(place(2).y > place(21).y);
	}

	#[test]
	fn splits_icon_sheets() {
		let sheet = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape" width="400" height="100" viewBox="0 0 100 25">
			<defs><linearGradient id="ink"><stop offset="0" style="stop-color:#1F262E"/></linearGradient></defs>
			<g inkscape:label="background"><rect width="100" height="25" fill="#eee"/></g>
			<g inkscape:label="icons">
				<g inkscape:label="command/Add.svg" transform="translate(0,0)" filter="url(#outline)"><path d="M2 2h20v20H2z" fill="url(#ink)"/></g>
				<g inkscape:label="command/Run.svg" transform="translate(30,0)"><circle cx="12" cy="12" r="10" stroke="#000" stroke-width="1.5" fill="none"/></g>
				<g inkscape:label="tree/Add.svg" transform="translate(60 0)"><rect x="4" y="4" width="16" height="16"/></g>
			</g>
			<text x="0" y="24">caption</text>
		</svg>"##;
		let split = split_icon_sheet(sheet).expect("a sheet");
		assert_eq!(split.cell, 24.);
		let names: Vec<&str> = split.icons.iter().map(|icon| icon.name.as_str()).collect();
		assert_eq!(names, ["command-Add", "Run", "tree-Add"]);
		assert_eq!(split.icons[1].folder.as_deref(), Some("command"));

		let icon = split.icons[0].svg(split.cell, 64.);
		assert!(icon.contains(r#"viewBox="0 0 24 24""#) && icon.contains(r#"width="64""#));
		assert!(icon.contains(r#"<linearGradient id="ink">"#), "definitions are kept");
		assert!(!icon.contains("translate") && !icon.contains("filter="), "placement and preview filters are dropped");
		assert!(usvg::Tree::from_str(&icon, &usvg::Options::default()).is_ok());
	}

	#[test]
	fn single_icons_are_not_sheets() {
		let icon = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><g transform="translate(2,2)"><path d="M0 0h4v4z"/></g><g transform="translate(4,4)"><path d="M0 0h4v4z"/></g><g transform="translate(6,6)"><path d="M0 0h4v4z"/></g></svg>"#;
		assert_eq!(split_icon_sheet(icon), None);
	}

	#[test]
	fn stroke_rules() {
		let config = IconSetConfig::default();
		assert_eq!(scaled_stroke_weight(2., 1., &config), 2.);
		let half = scaled_stroke_weight(4., 0.5, &config);
		assert!(half > 2. && half < 4.);
	}

	#[test]
	fn dark_theme_maps_white() {
		let config = IconSetConfig::default();
		let (bright, dark) = (&config.themes[0], &config.themes[1]);
		let mapped = transition_color(Color::WHITE, bright, dark, "bright");
		assert_eq!(color_to_hex(mapped), "#1b1b1f");
		let back = transition_color(mapped, dark, bright, "bright");
		assert_eq!(color_to_hex(back), "#ffffff");
	}
}
