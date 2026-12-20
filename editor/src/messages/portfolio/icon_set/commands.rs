//! The command line at the top of the window: typed commands (with short aliases, as in CAD programs) that start tools or act on the selection.

use super::IconSetMessage;
use super::icon_set_message::PathOperation;
use crate::messages::portfolio::document::graph_operation::utility_types::TransformIn;
use crate::messages::portfolio::document::utility_types::document_metadata::LayerNodeIdentifier;
use crate::messages::portfolio::document::utility_types::misc::{AlignAggregate, AlignAxis, FlipAxis, GroupFolderType};
use crate::messages::prelude::*;
use crate::messages::tool::tool_messages::corner_tool::CornerToolMessage;
use glam::{DAffine2, DVec2};
use graphene_std::vector::CornerStyle;
use graphene_std::vector::misc::BooleanOperation;

/// Every command with its aliases (the first name is the one shown) and what it does, as `help` lists them
pub const COMMANDS: &[(&[&str], &str)] = &[
	(&["Select", "sel", "s"], "Select tool"),
	(&["Rectangle", "rect", "rec", "r"], "Rectangle tool"),
	(&["Circle", "ellipse", "c", "e"], "Circle and ellipse tool"),
	(&["Polygon", "star", "shape"], "Polygon and star tool"),
	(&["Line", "l"], "Line tool"),
	(&["Polyline", "pl", "pline"], "Polyline: click each point, right-click ends"),
	(&["Pen", "p"], "Pen: click for corners, drag for curves"),
	(&["Spline", "curve", "crv", "interpcrv"], "Spline: click each point, right-click ends"),
	(&["Freehand", "sketch", "draw"], "Freehand tool"),
	(&["Points", "editpoints", "pts", "path", "pointson"], "Edit path points"),
	(&["Fillet", "round"], "Corner tool, rounding (Fillet 4 sets the radius)"),
	(&["Chamfer", "bevel"], "Corner tool, chamfering (Chamfer 2 sets the size)"),
	(&["Corner", "corners"], "Corner tool"),
	(&["Trim", "tr"], "Trim tool"),
	(&["Join", "j"], "Join the selected paths into one shape"),
	(&["Text", "t"], "Text tool"),
	(&["Fill", "bucket"], "Fill tool"),
	(&["Gradient"], "Gradient tool"),
	(&["Eyedropper", "pick"], "Eyedropper tool"),
	(&["Pan", "navigate", "zoom"], "Pan and zoom tool"),
	(&["Union", "booleanunion", "bu"], "Live union of the selection"),
	(&["Difference", "booleandifference", "bd", "subtract"], "Cut the upper shapes out of the lowest"),
	(&["Intersect", "booleanintersection", "bi"], "Keep where the selection overlaps"),
	(&["Exclude", "xor"], "Keep areas covered an odd number of times"),
	(&["Flatten", "explode", "topath"], "Make the selection an editable path"),
	(&["Offset"], "Offset the selected paths"),
	(&["Simplify"], "Simplify the selected paths"),
	(&["Smooth"], "Smooth the selected paths"),
	(&["Close", "closecrv"], "Close the selected paths"),
	(&["Reverse", "dir", "reversepath"], "Reverse the selected paths"),
	(&["Group", "g"], "Group the selection"),
	(&["Ungroup", "ug"], "Ungroup the selection"),
	(&["Delete", "del", "erase"], "Delete the selection"),
	(&["Duplicate", "copyinplace", "dup"], "Duplicate the selection"),
	(&["Copy", "cp"], "Copy the selection"),
	(&["Cut"], "Cut the selection"),
	(&["Paste"], "Paste"),
	(&["Undo", "u"], "Undo"),
	(&["Redo"], "Redo"),
	(&["SelAll", "all", "selectall"], "Select everything"),
	(&["SelNone", "none", "deselect"], "Select nothing"),
	(&["Move", "m"], "Move the selection: Move 4 -2 (in px)"),
	(&["Rotate", "ro"], "Rotate the selection: Rotate 45 (degrees)"),
	(&["Scale", "sc"], "Scale the selection about its center: Scale 2, or Scale 1.5 0.5"),
	(&["Mirror", "flip"], "Mirror the selection: Mirror (horizontal) or Mirror v"),
	(&["AlignLeft", "al"], "Align left edges to a point you click"),
	(&["AlignRight", "ar"], "Align right edges to a point you click"),
	(&["AlignTop", "at"], "Align top edges to a point you click"),
	(&["AlignBottom", "ab"], "Align bottom edges to a point you click"),
	(&["AlignCenter", "ac", "alignh"], "Align horizontal centers to a point you click"),
	(&["AlignMiddle", "am", "alignv"], "Align vertical centers to a point you click"),
	(&["ZoomExtents", "ze", "zea", "zoomall"], "Zoom to fit everything"),
	(&["Grid", "f7"], "Show or hide the grid"),
	(&["Snap", "osnap"], "Turn snapping on or off"),
	(&["Keylines"], "Show or hide the keylines"),
	(&["Guides"], "Show or hide the guide geometry"),
	(&["NewIcon", "new"], "Add a new base icon"),
	(&["Export"], "Export the icon set"),
	(&["Help", "?", "commands"], "List the commands"),
];

/// Commands that are followed by numbers or options (required for some, optional for others)
pub const COMMANDS_WITH_ARGUMENTS: &[&str] = &["Move", "Rotate", "Scale", "Fillet", "Chamfer"];

/// The command line's completions, one per command, found by any of its names
pub fn completions() -> Vec<crate::messages::layout::utility_types::widgets::input_widgets::TextSuggestion> {
	COMMANDS
		.iter()
		.map(|(names, description)| crate::messages::layout::utility_types::widgets::input_widgets::TextSuggestion {
			text: names[0].to_string(),
			description: description.to_string(),
			keywords: names.iter().map(|name| name.to_lowercase()).collect(),
			takes_arguments: COMMANDS_WITH_ARGUMENTS.contains(&names[0]),
		})
		.collect()
}

/// What running a command did: the messages to send and a short note for the command line
pub struct CommandOutcome {
	pub messages: Vec<Message>,
	pub feedback: String,
}

/// Finds a command by any of its names or aliases, case ignored
fn find(name: &str) -> Option<&'static str> {
	let name = name.to_lowercase();
	COMMANDS
		.iter()
		.find(|(names, _)| names.iter().any(|alias| alias.to_lowercase() == name))
		.map(|(names, _)| names[0])
}

/// Commands that start with what was typed, to suggest when nothing matches exactly
pub fn suggestions(prefix: &str) -> Vec<&'static str> {
	let prefix = prefix.to_lowercase();
	if prefix.is_empty() {
		return Vec::new();
	}
	COMMANDS
		.iter()
		.filter(|(names, _)| names.iter().any(|alias| alias.to_lowercase().starts_with(&prefix)))
		.map(|(names, _)| names[0])
		.collect()
}

/// The selected layers that move as a whole, leaving out any inside another selected one
fn selected_layers(document: &DocumentMessageHandler) -> Vec<LayerNodeIdentifier> {
	let interface = &document.network_interface;
	let metadata = document.metadata();
	let selected = interface.selected_nodes();
	selected
		.selected_visible_and_unlocked_layers(interface)
		.filter(|layer| !interface.is_artboard(&layer.to_node(), &[]))
		.filter(|layer| !layer.ancestors(metadata).skip(1).any(|ancestor| selected.selected_layers_contains(ancestor, metadata)))
		.collect()
}

/// Transforms each selected layer about the selection's center, in document space, as one undo step
fn transform_selection(document: &DocumentMessageHandler, action: &str, transform: impl Fn(DVec2) -> DAffine2) -> Result<Vec<Message>, String> {
	let layers = selected_layers(document);
	if layers.is_empty() {
		return Err("Select something first".into());
	}
	let metadata = document.metadata();
	let bounds = layers
		.iter()
		.filter_map(|&layer| metadata.bounding_box_document(layer))
		.reduce(|[min_a, max_a], [min_b, max_b]| [min_a.min(min_b), max_a.max(max_b)]);
	let center = bounds.map_or(DVec2::ZERO, |[min, max]| (min + max) / 2.);
	let to_viewport = metadata.document_to_viewport;
	let in_viewport = to_viewport * transform(center) * to_viewport.inverse();

	let mut messages: Vec<Message> = vec![DocumentMessage::AddTransaction.into(), DocumentMessage::NameInteraction { action: action.into() }.into()];
	messages.extend(layers.into_iter().map(|layer| {
		GraphOperationMessage::TransformChange {
			layer,
			transform: in_viewport,
			transform_in: TransformIn::Viewport,
			skip_rerender: false,
		}
		.into()
	}));
	Ok(messages)
}

fn numbers(arguments: &[&str]) -> Result<Vec<f64>, String> {
	arguments
		.iter()
		.map(|argument| argument.trim_end_matches(['°', '%']).replace(',', ".").parse::<f64>().map_err(|_| format!("\"{argument}\" isn't a number")))
		.collect()
}

fn corner_tool(style: CornerStyle, radius: Option<f64>) -> Vec<Message> {
	let mut messages: Vec<Message> = vec![ToolMessage::ActivateToolCorner.into(), CornerToolMessage::SetStyle { style: style.code() as u32 }.into()];
	if let Some(radius) = radius {
		messages.push(CornerToolMessage::SetRadius { radius }.into());
	}
	messages
}

fn align(axis: AlignAxis, aggregate: AlignAggregate) -> Vec<Message> {
	vec![ToolMessage::ActivateToolSelect.into(), SelectToolMessage::AlignToPoint { axis, aggregate }.into()]
}

fn boolean(operation: BooleanOperation) -> Vec<Message> {
	vec![
		DocumentMessage::GroupSelectedLayers {
			group_folder_type: GroupFolderType::BooleanOperation(operation),
		}
		.into(),
	]
}

/// Runs a typed command, such as `rect`, `fillet 4` or `move 2 0`
pub fn run_command(text: &str, document: Option<&DocumentMessageHandler>) -> Result<CommandOutcome, String> {
	let mut words = text.split_whitespace();
	let Some(typed) = words.next() else { return Err(String::new()) };
	let arguments: Vec<&str> = words.collect();
	let Some(command) = find(typed) else {
		let similar = suggestions(typed);
		return Err(match similar.as_slice() {
			[] => format!("Unknown command \"{typed}\". Type Help for the list."),
			_ => format!("Unknown command \"{typed}\". Did you mean {}?", similar.into_iter().take(4).collect::<Vec<_>>().join(", ")),
		});
	};
	let values = numbers(&arguments);
	let first_number = || values.as_ref().ok().and_then(|values| values.first().copied());

	let needs_document = || document.ok_or_else(|| String::from("Open a document first"));
	let pen = |polyline: bool| -> Vec<Message> { vec![ToolMessage::ActivateToolPen.into(), PenToolMessage::UpdateOptions { options: PenOptionsUpdate::Polyline(polyline) }.into()] };
	let path_operation = |operation: PathOperation| -> Vec<Message> { vec![IconSetMessage::AddPathOperation { operation }.into()] };

	let messages: Vec<Message> = match command {
		"Select" => vec![ToolMessage::ActivateToolSelect.into()],
		"Rectangle" => vec![ToolMessage::ActivateToolShapeRectangle.into()],
		"Circle" => vec![ToolMessage::ActivateToolShapeEllipse.into()],
		"Polygon" => vec![ToolMessage::ActivateToolShape.into()],
		"Line" => vec![ToolMessage::ActivateToolShapeLine.into()],
		"Polyline" => pen(true),
		"Pen" => pen(false),
		"Spline" => vec![ToolMessage::ActivateToolSpline.into()],
		"Freehand" => vec![ToolMessage::ActivateToolFreehand.into()],
		"Points" => vec![ToolMessage::ActivateToolPath.into()],
		"Fillet" => corner_tool(CornerStyle::Round, first_number()),
		"Chamfer" => corner_tool(CornerStyle::Chamfer, first_number()),
		"Corner" => vec![ToolMessage::ActivateToolCorner.into()],
		"Trim" => vec![ToolMessage::ActivateToolTrim.into()],
		"Join" => vec![IconSetMessage::JoinSelected.into()],
		"Text" => vec![ToolMessage::ActivateToolText.into()],
		"Fill" => vec![ToolMessage::ActivateToolFill.into()],
		"Gradient" => vec![ToolMessage::ActivateToolGradient.into()],
		"Eyedropper" => vec![ToolMessage::ActivateToolEyedropper.into()],
		"Pan" => vec![ToolMessage::ActivateToolNavigate.into()],
		"Union" => boolean(BooleanOperation::Union),
		"Difference" => boolean(BooleanOperation::SubtractFront),
		"Intersect" => boolean(BooleanOperation::Intersect),
		"Exclude" => boolean(BooleanOperation::Difference),
		"Flatten" => vec![NodeGraphMessage::AddPathNode.into()],
		"Offset" => path_operation(PathOperation::OffsetPath),
		"Simplify" => path_operation(PathOperation::Simplify),
		"Smooth" => path_operation(PathOperation::Smooth),
		"Close" => path_operation(PathOperation::ClosePaths),
		"Reverse" => path_operation(PathOperation::ReversePaths),
		"Group" => vec![
			DocumentMessage::GroupSelectedLayers {
				group_folder_type: GroupFolderType::Layer,
			}
			.into(),
		],
		"Ungroup" => vec![DocumentMessage::UngroupSelectedLayers.into()],
		"Delete" => vec![DocumentMessage::DeleteSelectedLayers.into()],
		"Duplicate" => vec![DocumentMessage::DuplicateSelectedLayers.into()],
		"Copy" => vec![ClipboardMessage::Copy.into()],
		"Cut" => vec![ClipboardMessage::Cut.into()],
		"Paste" => vec![ClipboardMessage::Paste.into()],
		"Undo" => vec![DocumentMessage::Undo.into()],
		"Redo" => vec![DocumentMessage::Redo.into()],
		"SelAll" => vec![DocumentMessage::SelectAllLayers.into()],
		"SelNone" => vec![DocumentMessage::DeselectAllLayers.into()],
		"Move" => {
			let values = values?;
			let (Some(&x), y) = (values.first(), values.get(1).copied().unwrap_or(0.)) else {
				return Err("Move needs a distance: Move 4 -2".into());
			};
			transform_selection(needs_document()?, "Moved by Command", |_| DAffine2::from_translation(DVec2::new(x, y)))?
		}
		"Rotate" => {
			let Some(degrees) = values?.first().copied() else { return Err("Rotate needs an angle: Rotate 45".into()) };
			transform_selection(needs_document()?, "Rotated by Command", |center| {
				DAffine2::from_translation(center) * DAffine2::from_angle(degrees.to_radians()) * DAffine2::from_translation(-center)
			})?
		}
		"Scale" => {
			let values = values?;
			let Some(&x) = values.first() else { return Err("Scale needs a factor: Scale 2, or Scale 1.5 0.5".into()) };
			let y = values.get(1).copied().unwrap_or(x);
			// A factor written as a percentage, like 150%, is taken as one
			let percent = arguments.first().is_some_and(|argument| argument.ends_with('%'));
			let (x, y) = if percent { (x / 100., y / 100.) } else { (x, y) };
			if x == 0. || y == 0. {
				return Err("A scale of 0 would flatten the selection".into());
			}
			transform_selection(needs_document()?, "Scaled by Command", |center| {
				DAffine2::from_translation(center) * DAffine2::from_scale(DVec2::new(x, y)) * DAffine2::from_translation(-center)
			})?
		}
		"Mirror" => {
			let vertical = arguments.first().is_some_and(|argument| matches!(argument.to_lowercase().as_str(), "v" | "vertical" | "y"));
			let flip_axis = if vertical { FlipAxis::Y } else { FlipAxis::X };
			vec![DocumentMessage::FlipSelectedLayers { flip_axis }.into()]
		}
		"AlignLeft" => align(AlignAxis::X, AlignAggregate::Min),
		"AlignRight" => align(AlignAxis::X, AlignAggregate::Max),
		"AlignCenter" => align(AlignAxis::X, AlignAggregate::Center),
		"AlignTop" => align(AlignAxis::Y, AlignAggregate::Min),
		"AlignBottom" => align(AlignAxis::Y, AlignAggregate::Max),
		"AlignMiddle" => align(AlignAxis::Y, AlignAggregate::Center),
		"ZoomExtents" => vec![DocumentMessage::ZoomCanvasToFitAll.into()],
		"Grid" => vec![DocumentMessage::ToggleGridVisibility.into()],
		"Snap" => vec![DocumentMessage::ToggleSnapping.into()],
		"Keylines" | "Guides" => {
			let document = needs_document()?;
			let mut config = document.icon_set.clone();
			if command == "Keylines" {
				config.keylines.visible = !config.keylines.visible;
			} else {
				config.guides.visible = !config.guides.visible;
			}
			vec![
				IconSetMessage::UpdateConfig {
					config: Box::new(config),
					label: None,
				}
				.into(),
			]
		}
		"NewIcon" => vec![IconSetMessage::NewIcon.into()],
		"Export" => vec![IconSetMessage::Export.into()],
		"Help" => {
			let names: Vec<&str> = COMMANDS.iter().map(|(names, _)| names[0]).collect();
			return Ok(CommandOutcome {
				messages: Vec::new(),
				feedback: format!("Commands: {}", names.join(", ")),
			});
		}
		_ => return Err(format!("\"{command}\" can't be run yet")),
	};

	let description = COMMANDS.iter().find(|(names, _)| names[0] == command).map_or("", |(_, description)| *description);
	Ok(CommandOutcome {
		messages,
		feedback: format!("{command}: {description}"),
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn aliases_and_case_find_the_same_command() {
		assert_eq!(find("PL"), Some("Polyline"));
		assert_eq!(find("polyline"), Some("Polyline"));
		assert_eq!(find("crv"), Some("Spline"));
		assert_eq!(find("nonsense"), None);
	}

	#[test]
	fn every_alias_is_unique() {
		let mut seen = std::collections::HashSet::new();
		for (names, _) in COMMANDS {
			for name in *names {
				assert!(seen.insert(name.to_lowercase()), "{name} is listed twice");
			}
		}
	}

	#[test]
	fn unknown_commands_suggest_similar_ones() {
		let Err(message) = run_command("ali", None) else { panic!("should not run") };
		assert!(message.contains("AlignLeft"), "{message}");
		assert!(run_command("rect", None).is_ok());
		assert!(run_command("move", None).is_err());
	}
}
