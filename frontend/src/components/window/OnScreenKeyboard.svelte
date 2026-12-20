<script lang="ts">
	import { getContext, onDestroy, onMount } from "svelte";
	import { onFloatingMenuOpenChange } from "/src/utility-functions/input";
	import type { EditorWrapper } from "/wrapper/pkg/graphite_wasm_wrapper";

	// A keyboard on the screen, opened when a text or number field is tapped with a finger (if enabled in the Preferences),
	// so the app can be used by touch alone. Its keys never take the focus, so they type into the field that has it.

	const LETTER_ROWS = [
		["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"],
		["q", "w", "e", "r", "t", "y", "u", "i", "o", "p"],
		["a", "s", "d", "f", "g", "h", "j", "k", "l", "-"],
		["z", "x", "c", "v", "b", "n", "m", ".", ",", "_"],
	];
	const SYMBOL_ROWS = [
		["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"],
		["#", "@", "&", "%", "+", "=", "*", "/", "\\", "|"],
		["(", ")", "[", "]", "{", "}", "<", ">", "'", "\u0022"],
		[":", ";", "!", "?", "~", "^", "$", "°", ",", "."],
	];
	// Number fields take math too, like 24/2 or 3*(4+1)
	const NUMBER_ROWS = [
		["7", "8", "9", "/"],
		["4", "5", "6", "*"],
		["1", "2", "3", "-"],
		["0", ".", "(", "+"],
	];

	// How far a finger on the space bar moves before it moves the caret, then how far for each character, in pixels
	const SWIPE_START = 8;
	const SWIPE_STEP = 14;

	let field: HTMLInputElement | HTMLTextAreaElement | undefined;
	let numeric = false;
	let shift = false;
	let symbols = false;
	let atTop = false;
	let lastPressWasTouch = false;

	const editor = getContext<EditorWrapper>("editor");
	// While the keyboard is open, presses on it never reach the canvas below (the desktop app otherwise sends those straight there),
	// and a press beside it on the canvas goes through the interface first, which closes the keyboard
	$: onFloatingMenuOpenChange("on-screen-keyboard", Boolean(field), editor);

	function isEditableField(target: EventTarget | undefined): target is HTMLInputElement | HTMLTextAreaElement {
		if (target instanceof HTMLTextAreaElement) return !target.readOnly && !target.disabled;
		if (!(target instanceof HTMLInputElement)) return false;
		return !target.readOnly && !target.disabled && ["text", "search", "number", "email", "url", "tel", ""].includes(target.type);
	}

	function insideKeyboard(target: EventTarget | undefined): boolean {
		return target instanceof Element && Boolean(target.closest("[data-on-screen-keyboard]"));
	}

	function onPointerDown(e: PointerEvent) {
		if (insideKeyboard(e.target || undefined)) return;
		lastPressWasTouch = e.pointerType === "touch";
		// A press anywhere beside the keyboard and its field (also on the canvas) closes it and applies what was typed
		// (presses on the field's own widget, like its list of completions, don't count)
		const ownWidget = field?.closest("[data-field-input]");
		if (field && e.target !== field && !(e.target instanceof Node && ownWidget?.contains(e.target))) close();
	}

	function onFocusIn(e: FocusEvent) {
		const target = e.target || undefined;
		if (!lastPressWasTouch || !isEditableField(target)) return;
		field = target;
		numeric = Boolean(field.closest("[data-number-input]")) || field.inputMode === "decimal" || field.inputMode === "numeric";
		shift = false;
		symbols = false;
		// The keyboard sits at the bottom unless that would cover the field
		const rect = field.getBoundingClientRect();
		atTop = rect.bottom > window.innerHeight * 0.55;
	}

	function onFocusOut(e: FocusEvent) {
		if (e.target !== field) return;
		// Keys never take the focus, so losing it means the field is done with
		field = undefined;
	}

	function close() {
		const target = field;
		field = undefined;
		if (target && document.activeElement === target) target.blur();
	}

	// What each key does, looked up when it is pressed
	const keyActions = new WeakMap<Element, () => void>();
	function keyAction(node: HTMLElement, action: () => void) {
		keyActions.set(node, action);
		return {
			update(next: () => void) {
				keyActions.set(node, next);
			},
		};
	}

	// Presses on the keyboard are kept from moving the focus (or turning into mouse presses and clicks that would) so the field keeps it
	function holdFocus(node: HTMLElement) {
		const swallow = (e: Event) => {
			e.preventDefault();
			e.stopPropagation();
		};
		// The space bar types a space when let go of without moving, and dragged sideways moves the caret instead
		let swipe: { pointerId: number; startX: number; caret: number; moved: boolean } | undefined;
		const press = (e: PointerEvent) => {
			swallow(e);
			const key = e.target instanceof Element ? e.target.closest<HTMLElement>("[data-key]") : undefined;
			if (key?.hasAttribute("data-key-swipe") && field) {
				swipe = { pointerId: e.pointerId, startX: e.clientX, caret: field.selectionStart ?? field.value.length, moved: false };
				node.setPointerCapture(e.pointerId);
				return;
			}
			if (key) keyActions.get(key)?.();
		};
		const move = (e: PointerEvent) => {
			if (!swipe || e.pointerId !== swipe.pointerId || !field) return;
			swallow(e);
			const travel = e.clientX - swipe.startX;
			if (!swipe.moved && Math.abs(travel) < SWIPE_START) return;
			swipe.moved = true;
			setCaret(swipe.caret + Math.trunc(travel / SWIPE_STEP));
		};
		const release = (e: PointerEvent) => {
			if (!swipe || e.pointerId !== swipe.pointerId) return;
			swallow(e);
			if (!swipe.moved && e.type === "pointerup") type(" ");
			swipe = undefined;
		};
		const options = { capture: true, passive: false };
		node.addEventListener("pointerdown", press, options);
		node.addEventListener("pointermove", move, options);
		node.addEventListener("pointerup", release, options);
		node.addEventListener("pointercancel", release, options);
		["mousedown", "touchstart", "touchend", "click", "contextmenu"].forEach((name) => node.addEventListener(name, swallow, options));
		return {
			destroy() {
				node.removeEventListener("pointerdown", press, options);
				node.removeEventListener("pointermove", move, options);
				node.removeEventListener("pointerup", release, options);
				node.removeEventListener("pointercancel", release, options);
				["mousedown", "touchstart", "touchend", "click", "contextmenu"].forEach((name) => node.removeEventListener(name, swallow, options));
			},
		};
	}

	function type(text: string) {
		if (!field) return;
		field.focus();
		const character = shift && text.length === 1 ? text.toUpperCase() : text;
		// Typed as the browser would, so the field's own input handling sees it
		if (!document.execCommand("insertText", false, character)) {
			const start = field.selectionStart ?? field.value.length;
			const end = field.selectionEnd ?? field.value.length;
			field.setRangeText(character, start, end, "end");
			field.dispatchEvent(new Event("input", { bubbles: true }));
		}
		if (shift) shift = false;
	}

	function backspace() {
		if (!field) return;
		field.focus();
		if (!document.execCommand("delete", false)) {
			const start = field.selectionStart ?? 0;
			const end = field.selectionEnd ?? 0;
			field.setRangeText("", start === end ? Math.max(0, start - 1) : start, end, "end");
			field.dispatchEvent(new Event("input", { bubbles: true }));
		}
	}

	function setCaret(position: number) {
		if (!field) return;
		const clamped = Math.max(0, Math.min(field.value.length, position));
		field.setSelectionRange(clamped, clamped);
	}

	function moveCaret(by: number) {
		if (!field) return;
		setCaret((field.selectionStart ?? 0) + by);
	}

	function key(name: string, extra: KeyboardEventInit = {}) {
		field?.dispatchEvent(new KeyboardEvent("keydown", { key: name, code: name, bubbles: true, cancelable: true, ...extra }));
	}

	// Enter applies the value (a multi-line field takes Ctrl+Enter for that), then the keyboard closes
	function enter() {
		if (!field) return;
		const target = field;
		key("Enter", target instanceof HTMLTextAreaElement ? { ctrlKey: true, metaKey: true } : {});
		close();
	}

	function cancel() {
		if (!field) return;
		key("Escape");
		close();
	}

	onMount(() => {
		window.addEventListener("pointerdown", onPointerDown, true);
		window.addEventListener("focusin", onFocusIn, true);
		window.addEventListener("focusout", onFocusOut, true);
	});
	onDestroy(() => {
		onFloatingMenuOpenChange("on-screen-keyboard", false, editor);
		window.removeEventListener("pointerdown", onPointerDown, true);
		window.removeEventListener("focusin", onFocusIn, true);
		window.removeEventListener("focusout", onFocusOut, true);
	});

	$: rows = numeric ? NUMBER_ROWS : symbols ? SYMBOL_ROWS : LETTER_ROWS;
</script>

{#if field}
	<!-- Every key acts on press and keeps the focus where it is -->
	<div class="on-screen-keyboard" class:numeric class:at-top={atTop} data-on-screen-keyboard use:holdFocus>
		{#each rows as row}
			<div class="row">
				{#each row as character}
					<div data-key class="key" use:keyAction={() => type(character)}>{shift && !numeric ? character.toUpperCase() : character}</div>
				{/each}
			</div>
		{/each}
		<div class="row">
			{#if numeric}
				<div data-key class="key wide" use:keyAction={() => type(")")}>)</div>
				<div data-key class="key" use:keyAction={() => moveCaret(-1)}>◀</div>
				<div data-key class="key" use:keyAction={() => moveCaret(1)}>▶</div>
			{:else}
				<div data-key class="key wide" class:held={shift} use:keyAction={() => (shift = !shift)}>⇧ Shift</div>
				<div data-key class="key wide" class:held={symbols} use:keyAction={() => (symbols = !symbols)}>{symbols ? "abc" : "#+="}</div>
				<div data-key data-key-swipe class="key space" use:keyAction={() => type(" ")} title="Drag sideways to move the cursor">⟷ Space</div>
				<div data-key class="key" use:keyAction={() => moveCaret(-1)}>◀</div>
				<div data-key class="key" use:keyAction={() => moveCaret(1)}>▶</div>
			{/if}
			<div data-key class="key wide" use:keyAction={() => backspace()}>⌫</div>
			<div data-key class="key wide" use:keyAction={() => cancel()}>Esc</div>
			<div data-key class="key wide enter" use:keyAction={() => enter()}>Enter</div>
		</div>
	</div>
{/if}

<style lang="scss">
	.on-screen-keyboard {
		position: fixed;
		left: 50%;
		bottom: 8px;
		transform: translateX(-50%);
		z-index: 2000;
		display: flex;
		flex-direction: column;
		gap: 6px;
		padding: 8px;
		width: min(760px, calc(100vw - 16px));
		border-radius: 10px;
		background: rgba(30, 31, 35, 0.96);
		box-shadow: 0 4px 20px rgba(0, 0, 0, 0.6);
		touch-action: none;
		user-select: none;

		&.at-top {
			top: 40px;
			bottom: auto;
		}

		&.numeric {
			width: min(360px, calc(100vw - 16px));
		}

		.row {
			display: flex;
			gap: 6px;
		}

		.key {
			flex: 1 1 0;
			min-width: 0;
			height: 48px;
			margin: 0;
			padding: 0 4px;
			border: none;
			border-radius: 6px;
			background: var(--color-5-dullgray);
			color: var(--color-e-nearwhite);
			font-size: 18px;
			font-family: inherit;
			display: flex;
			align-items: center;
			justify-content: center;
			user-select: none;
			cursor: default;

			&:active {
				background: var(--color-7-middlegray);
			}

			&.wide {
				flex-grow: 1.5;
				font-size: 14px;
			}

			&.space {
				flex-grow: 4;
				font-size: 14px;
			}

			&.held {
				background: var(--color-e-nearwhite);
				color: var(--color-2-mildblack);
			}

			&.enter {
				background: var(--color-e-nearwhite);
				color: var(--color-2-mildblack);
			}
		}
	}
</style>
