<script lang="ts">
 import { COLOR_VALUES, PEN_WIDTHS, kindOf, simplify, type Tool } from './annotations';
 import type { NoteView } from './reader-notes';
 let { page, widthPt, heightPt, views, tool, penColor, penWidth, oncommit, onerase }: {
  page: number; widthPt: number; heightPt: number; views: NoteView[]; tool: Tool; penColor: string; penWidth: number;
  oncommit: (points: [number, number, number][]) => void; onerase: (x: number, y: number) => void;
 } = $props();
 let drawing = $state.raw<[number, number, number][] | null>(null);
 const sx = (x: number) => x * widthPt / 10000, sy = (y: number) => y * heightPt / 10000;
 const path = (points: [number, number, number][]) => points.map(([x, y], i) => `${i ? 'L' : 'M'}${sx(x).toFixed(2)} ${sy(y).toFixed(2)}`).join('');
 function point(event: PointerEvent): [number, number, number] {
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
  const clamp = (v: number) => Math.max(0, Math.min(10000, Math.round(v * 10000)));
  return [clamp((event.clientX - box.left) / box.width), clamp((event.clientY - box.top) / box.height), Math.round((event.pressure || 0.5) * 1000)];
 }
 function down(event: PointerEvent) {
  if (event.button !== 0) return;
  event.preventDefault();
  (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  const p = point(event);
  if (tool === 'pen') drawing = [p];
  else onerase(p[0], p[1]);
 }
 function move(event: PointerEvent) {
  if (!(event.buttons & 1)) return;
  const p = point(event);
  if (tool === 'pen' && drawing) drawing = [...drawing, p];
  else if (tool === 'erase') onerase(p[0], p[1]);
 }
 function up() {
  const stroke = drawing;
  drawing = null;
  if (stroke && stroke.length > 1) oncommit(simplify(stroke));
 }
</script>
<svg class="annotation-layer" viewBox={`0 0 ${widthPt} ${heightPt}`} aria-hidden="true">
 {#each views as view (view.memo.id)}
  {@const m = view.memo}
  {#if kindOf(m) === 'highlight'}
   {#each m.rects ?? [] as [x, y, w, h], i (i)}<rect class="highlight" x={sx(x)} y={sy(y)} width={sx(w)} height={sy(h)} fill={COLOR_VALUES[m.color ?? 'yellow']} />{/each}
  {:else if kindOf(m) === 'ink' && m.points}
   <path d={path(m.points)} stroke={COLOR_VALUES[m.color ?? 'black']} stroke-width={PEN_WIDTHS[m.width ?? 2]} />
  {/if}
 {/each}
 {#if drawing}<path d={path(drawing)} stroke={COLOR_VALUES[penColor]} stroke-width={PEN_WIDTHS[penWidth]} />{/if}
</svg>
{#if tool === 'pen' || tool === 'erase'}
 <!-- svelte-ignore a11y_no_static_element_interactions (Pointer drawing surface; keyboard users use the memo list.) -->
 <div class="ink-capture" class:erasing={tool === 'erase'} data-page={page} onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={() => drawing = null}></div>
{/if}
<style>
 .annotation-layer { position:absolute; inset:0; width:100%; height:100%; z-index:4; pointer-events:none; overflow:visible; }
 .highlight { opacity:.45; mix-blend-mode:multiply; }
 path { fill:none; stroke-linecap:round; stroke-linejoin:round; }
 .ink-capture { position:absolute; inset:0; z-index:12; cursor:crosshair; touch-action:none; }
 .ink-capture.erasing { cursor:cell; }
</style>
