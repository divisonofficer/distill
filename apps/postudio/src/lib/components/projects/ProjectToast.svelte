<script lang="ts">
	import { projectToast } from '$lib/projects';

	let timer: ReturnType<typeof setTimeout> | undefined;
	$effect(() => {
		const toast = $projectToast;
		clearTimeout(timer);
		if (toast) timer = setTimeout(() => projectToast.set(null), 5500);
		return () => clearTimeout(timer);
	});
</script>

{#if $projectToast}
	<div class="toast" role="status">
		<span>{$projectToast.message}</span>
		{#each $projectToast.actions as action (action.label)}
			{#if action.href}<a href={action.href} onclick={() => projectToast.set(null)}>{action.label}</a>
			{:else}<button type="button" onclick={async () => { projectToast.set(null); await action.run?.(); }}>{action.label}</button>{/if}
		{/each}
		<button type="button" class="x" aria-label="닫기" onclick={() => projectToast.set(null)}>×</button>
	</div>
{/if}

<style>
	.toast { position:fixed; left:50%; bottom:calc(24px + env(safe-area-inset-bottom)); transform:translateX(-50%); z-index:200; display:flex; align-items:center; gap:12px; max-width:calc(100vw - 24px); padding:9px 10px 9px 14px; border-radius:12px; background:#1f1f23; color:#fff; font-size:13px; font-weight:600; box-shadow:0 10px 30px #0004; animation:toast-in .2s ease both; }
	span { min-width:0; overflow-wrap:anywhere; }
	a, button { border:0; background:transparent; padding:4px 6px; color:#8fb0ff; font:inherit; font-weight:700; font-size:12.5px; cursor:pointer; text-decoration:none; white-space:nowrap; }
	.x { color:#b4b4ba; }
	@keyframes toast-in { from { opacity:0; transform:translate(-50%,6px); } to { opacity:1; transform:translate(-50%,0); } }
	@media (prefers-reduced-motion: reduce) { .toast { animation:none; } }
</style>
