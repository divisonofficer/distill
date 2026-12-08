<script lang="ts">
	import { onMount } from 'svelte';
	// The experiment-oriented research workspace is retired; research now lives in 연구 프로젝트.
	onMount(() => location.replace('/projects'));
</script>

<p role="status" class="p-6 text-sm text-neutral-500">연구 워크스페이스는 <a class="underline" href="/projects">연구 프로젝트</a>로 합쳐졌어요. 이동하는 중…</p>
