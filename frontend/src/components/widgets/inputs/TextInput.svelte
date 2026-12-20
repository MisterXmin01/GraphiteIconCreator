<script lang="ts">
	import { createEventDispatcher } from "svelte";
	import FieldInput from "/src/components/widgets/inputs/FieldInput.svelte";
	import type { ActionShortcut, TextSuggestion, WidgetSizing } from "/wrapper/pkg/graphite_wasm_wrapper";

	const dispatch = createEventDispatcher<{ commitText: string }>();

	// Content
	export let value: string;
	export let label: string | undefined = undefined;
	export let placeholder: string | undefined = undefined;
	export let disabled = false;
	// Completions listed below the field while typing
	export let suggestions: TextSuggestion[] = [];
	// Styling
	export let narrow = false;
	export let centered = false;
	export let sizing: Partial<WidgetSizing> | undefined = undefined;
	export let holdsWidthWhileEditing = true;
	// Tooltips
	export let tooltipLabel: string | undefined = undefined;
	export let tooltipDescription: string | undefined = undefined;
	export let tooltipShortcut: ActionShortcut | undefined = undefined;

	let className = "";
	export { className as class };
	export let classes: Record<string, boolean> = {};

	let self: FieldInput | undefined;
	let editing = false;

	// What's typed (not what browsing the completions put in the field), and which completion is highlighted
	let typed = "";
	let highlighted = -1;
	const MAX_SUGGESTIONS = 8;

	$: query = typed.trimStart().toLowerCase();
	$: matches = editing && query && !query.includes(" ") ? findMatches(query) : [];
	// Once arguments are being typed, the command they belong to stays shown as a reminder
	$: argumentHint = editing && query.includes(" ") ? suggestions.find((suggestion) => suggestion.keywords.includes(query.split(" ")[0])) : undefined;

	function findMatches(text: string): TextSuggestion[] {
		const starting = suggestions.filter((suggestion) => suggestion.keywords.some((keyword) => keyword.startsWith(text)));
		const containing = suggestions.filter((suggestion) => !starting.includes(suggestion) && suggestion.keywords.some((keyword) => keyword.includes(text)));
		// An exact name comes first, so the command that runs on Enter is at the top
		const exact = starting.filter((suggestion) => suggestion.keywords.includes(text));
		return [...exact, ...starting.filter((suggestion) => !exact.includes(suggestion)), ...containing].slice(0, MAX_SUGGESTIONS);
	}

	// The list is placed on the page itself, so a toolbar or panel that clips its contents can't cut it off
	let listPosition = "";
	$: if (matches.length > 0 || argumentHint) listPosition = placeList();
	function placeList(): string {
		const rect = self?.element()?.getBoundingClientRect();
		if (!rect) return "";
		return `left: ${rect.left}px; top: ${rect.bottom + 2}px; min-width: ${rect.width}px`;
	}

	function onTyped(text: string) {
		typed = text;
		highlighted = -1;
	}

	// Arrow keys browse the completions, putting each in the field so Enter runs it, and Tab takes the highlighted (or first) one
	function onKeyDown(e: KeyboardEvent) {
		if (matches.length === 0) return;
		if (e.key === "ArrowDown" || e.key === "ArrowUp") {
			e.preventDefault();
			const step = e.key === "ArrowDown" ? 1 : -1;
			highlighted = (highlighted + step + matches.length + 1) % (matches.length + 1);
			if (highlighted === matches.length) highlighted = -1;
			self?.setInputElementValue(highlighted >= 0 ? matches[highlighted].text : typed);
		} else if (e.key === "Tab") {
			e.preventDefault();
			e.stopPropagation();
			fill(matches[Math.max(highlighted, 0)], false);
		}
	}

	// Picking a completion puts it in the field: one that needs more typed waits for it, and any other runs at once
	function fill(suggestion: TextSuggestion, commitIfComplete: boolean) {
		const input = self?.element();
		if (!input) return;
		const text = suggestion.takesArguments ? `${suggestion.text} ` : suggestion.text;
		input.value = text;
		input.dispatchEvent(new Event("input", { bubbles: true }));
		input.setSelectionRange(text.length, text.length);
		if (commitIfComplete && !suggestion.takesArguments) onTextChanged();
	}

	function onTextFocused() {
		editing = true;
		typed = "";
		highlighted = -1;

		self?.selectAllText(value);
	}

	// Called only when `value` is changed from the <input> element via user input and committed, either with the
	// enter key (via the `change` event) or when the <input> element is unfocused (with the `blur` event binding)
	function onTextChanged() {
		// The `unFocus()` call in `onTextChangeCanceled()` causes itself to be run again, so this if statement skips a second run
		if (!editing) return;

		// Capture before `onTextChangeCanceled` blurs the input
		const currentValue = self?.getValue();

		onTextChangeCanceled();

		// Only commit on a real edit, so a blur fired when the focused input is removed from the DOM (e.g., from a picker closing
		// during hover transfer) doesn't round-trip the original value back to the backend and overwrite concurrent state.
		if (self && currentValue !== undefined && currentValue !== value) {
			dispatch("commitText", currentValue);
		}

		// Required if value is not changed by the parent component upon update:value event
		// (a field with completions, like a command line, is cleared for the next entry instead)
		self?.setInputElementValue(suggestions.length > 0 ? value : self.getValue());
	}

	function onTextChangeCanceled() {
		editing = false;
		typed = "";

		self?.unFocus();
	}

	export function focus() {
		self?.focus();
	}

	export function element(): HTMLInputElement | HTMLTextAreaElement | undefined {
		return self?.element();
	}
</script>

<FieldInput
	class={`text-input ${className}`.trim()}
	classes={{ centered, ...classes }}
	{value}
	on:value
	on:value={(e) => editing && onTyped(e.detail)}
	on:keydown={onKeyDown}
	on:textFocused={onTextFocused}
	on:textChanged={onTextChanged}
	on:textChangeCanceled={onTextChangeCanceled}
	spellcheck={true}
	{label}
	{disabled}
	{narrow}
	{tooltipLabel}
	{tooltipDescription}
	{tooltipShortcut}
	{placeholder}
	{sizing}
	{holdsWidthWhileEditing}
	data-text-input
	bind:this={self}
>
	{#if matches.length > 0 || argumentHint}
		<!-- Pressing a completion keeps the focus in the field -->
		<div class="suggestions" style={listPosition} data-floating-menu-content on:pointerdown|preventDefault on:mousedown|preventDefault>
			{#if matches.length > 0}
				{#each matches as suggestion, index}
					<div class="suggestion" class:highlighted={index === highlighted} on:pointerup={() => fill(suggestion, true)}>
						<span class="name">{suggestion.text}</span>
						<span class="description">{suggestion.description}</span>
					</div>
				{/each}
			{:else if argumentHint}
				<div class="suggestion hint">
					<span class="name">{argumentHint.text}</span>
					<span class="description">{argumentHint.description}</span>
				</div>
			{/if}
		</div>
	{/if}
</FieldInput>

<style lang="scss">
	.text-input {
		flex-shrink: 0;

		.suggestions {
			position: fixed;
			z-index: 1000;
			max-width: 480px;
			padding: 4px 0;
			border-radius: 4px;
			background: var(--color-2-mildblack);
			box-shadow: rgba(0, 0, 0, 0.5) 0 2px 4px;
			white-space: nowrap;

			.suggestion {
				display: flex;
				gap: 12px;
				align-items: baseline;
				padding: 4px 8px;
				line-height: 18px;
				cursor: pointer;

				.name {
					color: var(--color-e-nearwhite);
					min-width: 90px;
				}

				.description {
					color: var(--color-8-uppergray);
					overflow: hidden;
					text-overflow: ellipsis;
				}

				&:hover,
				&.highlighted {
					background: var(--color-4-dimgray);
				}

				&.hint {
					cursor: default;
					background: none;
				}
			}
		}

		input {
			text-align: left;
		}

		&.centered {
			input:not(:focus) {
				text-align: center;
			}
		}
	}
</style>
