<script lang="ts">
	import LayoutCol from "/src/components/layout/LayoutCol.svelte";
	import LayoutRow from "/src/components/layout/LayoutRow.svelte";
	import WidgetLayout from "/src/components/widgets/WidgetLayout.svelte";
	import { iconCode, svgCodePanelLayout } from "/src/stores/portfolio";

	const PREVIEW_SIZES = [16, 24, 32];

	// An <img> with a data URL shows the markup without running anything inside it
	$: source = $iconCode.svg ? `data:image/svg+xml;charset=utf-8,${encodeURIComponent($iconCode.svg)}` : "";
	$: bytes = new TextEncoder().encode($iconCode.svg).length;

	// The native-size preview is capped so large icons still fit beside the small ones
	function size4(size: number): number {
		return Math.min(Math.max(size, 1), 64);
	}
</script>

<LayoutCol class="svg-code-panel">
	<LayoutRow class="header">
		<WidgetLayout layout={svgCodePanelLayout} layoutTarget="SvgCodePanel" />
	</LayoutRow>
	{#if source}
		<LayoutRow class="previews">
			{#each ["light", "dark"] as theme}
				<LayoutRow class={`backdrop ${theme}`} tooltipLabel={`Actual size on a ${theme} background`}>
					{#each PREVIEW_SIZES as size}
						<LayoutCol class="preview">
							<img src={source} width={size} height={size} alt={`${$iconCode.name} at ${size} px`} />
							<span class="size">{size}</span>
						</LayoutCol>
					{/each}
					<LayoutCol class="preview">
						<img class="pixelated" src={source} width={size4($iconCode.size)} height={size4($iconCode.size)} alt={`${$iconCode.name} at native size`} />
						<span class="size">{$iconCode.size}</span>
					</LayoutCol>
				</LayoutRow>
			{/each}
		</LayoutRow>
		<LayoutCol class="code" scrollableY={true}>
			<pre>{$iconCode.svg}</pre>
		</LayoutCol>
		<LayoutRow class="footer">{bytes} bytes</LayoutRow>
	{/if}
</LayoutCol>

<style lang="scss">
	.svg-code-panel {
		flex-grow: 1;
		min-height: 0;

		.header {
			flex: 0 0 auto;
			padding: 4px 8px;
		}

		.previews {
			flex: 0 0 auto;
			gap: 4px;
			padding: 0 8px 4px;

			.backdrop {
				flex: 1 1 0;
				align-items: flex-end;
				justify-content: space-evenly;
				gap: 8px;
				padding: 8px 4px 4px;
				border-radius: 2px;

				&.light {
					background: #f4f5f7;
					color: #555;
				}

				&.dark {
					background: #1e1f23;
					color: #aaa;
				}
			}

			.preview {
				align-items: center;
				gap: 2px;

				.size {
					font-size: 10px;
					line-height: 1;
				}

				.pixelated {
					image-rendering: pixelated;
				}
			}
		}

		.code {
			flex: 1 1 0;
			min-height: 0;
			margin: 0 8px;
			background: var(--color-1-nearblack);
			border-radius: 2px;

			pre {
				margin: 0;
				padding: 8px;
				font-family: "Source Code Pro", monospace;
				font-size: 11px;
				line-height: 1.5;
				white-space: pre-wrap;
				word-break: break-all;
				user-select: text;
				color: var(--color-e-nearwhite);
			}
		}

		.footer {
			flex: 0 0 auto;
			padding: 2px 8px 4px;
			font-size: 10px;
			color: var(--color-8-uppergray);
		}
	}
</style>
