// Pressing and holding a finger on the interface acts as a right click, opening the menu a right click would (a layer's
// context menu, a tool's flyout and so on), so the app can be used by touch alone. On the desktop app, a finger held on
// the canvas is turned into a right click natively instead, since canvas touches never reach the page there.

const LONG_PRESS_MS = 500;
const LONG_PRESS_TOLERANCE = 10;

let pressTimer: ReturnType<typeof setTimeout> | undefined;
let pressStart: { x: number; y: number; target: Element } | undefined;

function onPointerDown(e: PointerEvent) {
	cancelPress();
	if (e.pointerType !== "touch" || !(e.target instanceof Element)) return;
	// The canvas has its own handling of fingers
	if (e.target.closest("[data-viewport], [data-viewport-container]")) return;

	pressStart = { x: e.clientX, y: e.clientY, target: e.target };
	pressTimer = setTimeout(() => {
		if (!pressStart) return;
		const { x, y, target } = pressStart;
		pressStart = undefined;
		target.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: x, clientY: y, button: 2, buttons: 2 }));
		swallowNextClick();
	}, LONG_PRESS_MS);
}

function onPointerMove(e: PointerEvent) {
	if (pressStart && Math.hypot(e.clientX - pressStart.x, e.clientY - pressStart.y) > LONG_PRESS_TOLERANCE) cancelPress();
}

function cancelPress() {
	clearTimeout(pressTimer);
	pressTimer = undefined;
	pressStart = undefined;
}

// The finger lifting after a long press would otherwise also click what's under it, and the browser may add its own context menu event
function swallowNextClick() {
	const swallow = (e: Event) => {
		e.preventDefault();
		e.stopImmediatePropagation();
	};
	const stop = () => {
		removeEventListener("click", swallow, true);
		removeEventListener("contextmenu", swallowNative, true);
	};
	const swallowNative = (e: MouseEvent) => {
		if (e.isTrusted) swallow(e);
	};
	addEventListener("click", swallow, true);
	addEventListener("contextmenu", swallowNative, true);
	setTimeout(stop, 700);
}

export function installTouchLongPress(): () => void {
	addEventListener("pointerdown", onPointerDown, true);
	addEventListener("pointermove", onPointerMove, true);
	addEventListener("pointerup", cancelPress, true);
	addEventListener("pointercancel", cancelPress, true);
	return () => {
		removeEventListener("pointerdown", onPointerDown, true);
		removeEventListener("pointermove", onPointerMove, true);
		removeEventListener("pointerup", cancelPress, true);
		removeEventListener("pointercancel", cancelPress, true);
		cancelPress();
	};
}
