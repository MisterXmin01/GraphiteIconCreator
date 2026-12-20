<script lang="ts">
	import { onDestroy, onMount } from "svelte";
	import LayoutRow from "/src/components/layout/LayoutRow.svelte";
	import { setOnScreenModifiers } from "/src/utility-functions/keyboard-entry";

	// Same bit positions as the keyboard modifiers bitfield
	const MODIFIERS = [
		{ name: "Shift", bit: 1 << 0 },
		{ name: "Ctrl", bit: 1 << 2 },
		{ name: "Alt", bit: 1 << 1 },
	];

	let held = 0;
	// A tap holds a modifier for the next gesture; a double tap locks it until tapped again
	let locked = 0;
	let lastTap: { bit: number; time: number } | undefined;

	$: setOnScreenModifiers(held);

	function toggle(bit: number) {
		const now = Date.now();
		if (lastTap?.bit === bit && now - lastTap.time < 350) {
			locked ^= bit;
			held = locked & bit ? held | bit : held & ~bit;
		} else {
			held ^= bit;
			if (!(held & bit)) locked &= ~bit;
		}
		lastTap = { bit, time: now };
	}

	// One-shot modifiers are released after the gesture they applied to
	function releaseOneShot(e: PointerEvent) {
		if (e.target instanceof Element && e.target.closest("[data-touch-quick-bar]")) return;
		if (held & ~locked) setTimeout(() => (held &= locked), 0);
	}

	onMount(() => {
		window.addEventListener("pointerup", releaseOneShot);
	});
	onDestroy(() => {
		window.removeEventListener("pointerup", releaseOneShot);
		setOnScreenModifiers(0);
	});

	function sendKey(key: string, code: string, ctrlKey = false, shiftKey = false) {
		const init = { key, code, ctrlKey, shiftKey, bubbles: true, cancelable: true };
		window.dispatchEvent(new KeyboardEvent("keydown", init));
		window.dispatchEvent(new KeyboardEvent("keyup", init));
	}
</script>

<!-- Floating bar with on-screen modifier keys and frequent actions, for working without a keyboard -->
<LayoutRow class="touch-quick-bar" data-touch-quick-bar>
	{#each MODIFIERS as modifier}
		<button
			class="key"
			class:held={held & modifier.bit}
			class:locked={locked & modifier.bit}
			title={`${modifier.name}: tap to hold for the next gesture, double tap to lock`}
			on:pointerdown|preventDefault|stopPropagation={() => toggle(modifier.bit)}>{modifier.name}</button
		>
	{/each}
	<span class="divider"></span>
	<button class="key" title="Undo" on:pointerdown|preventDefault|stopPropagation={() => sendKey("z", "KeyZ", true)}>Undo</button>
	<button class="key" title="Redo" on:pointerdown|preventDefault|stopPropagation={() => sendKey("z", "KeyZ", true, true)}>Redo</button>
	<button class="key" title="Delete the selection" on:pointerdown|preventDefault|stopPropagation={() => sendKey("Delete", "Delete")}>Delete</button>
	<button class="key" title="Cancel or deselect" on:pointerdown|preventDefault|stopPropagation={() => sendKey("Escape", "Escape")}>Esc</button>
	<button class="key" title="Confirm" on:pointerdown|preventDefault|stopPropagation={() => sendKey("Enter", "Enter")}>Enter</button>
</LayoutRow>

<style lang="scss">
	.touch-quick-bar {
		position: absolute;
		left: 50%;
		bottom: 40px;
		transform: translateX(-50%);
		z-index: 1000;
		gap: 4px;
		padding: 4px;
		border-radius: 8px;
		background: rgba(30, 31, 35, 0.92);
		box-shadow: 0 2px 12px rgba(0, 0, 0, 0.5);
		touch-action: none;

		.key {
			min-width: 48px;
			height: 44px;
			padding: 0 10px;
			border: none;
			border-radius: 6px;
			background: var(--color-4-dimgray);
			color: var(--color-e-nearwhite);
			font: inherit;
			font-size: 13px;

			&.held {
				background: var(--color-e-nearwhite);
				color: var(--color-2-mildblack);
			}

			&.locked {
				box-shadow: inset 0 -3px 0 var(--color-data-vector, #3d85e0);
			}
		}

		.divider {
			width: 1px;
			margin: 6px 4px;
			background: var(--color-5-dullgray);
		}
	}
</style>
