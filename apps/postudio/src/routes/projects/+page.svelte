<script lang="ts">
	import { goto } from '$app/navigation';
	import { onMount } from 'svelte';
	import { currentProject, projectsApi } from '$lib/projects';

	// On a wide screen the project opened last comes back by itself; the list stays on the left.
	let empty = $state(false);
	onMount(async () => {
		try {
			const list = await projectsApi.list();
			const target = list.find((p) => p.id === currentProject()) ?? list.find((p) => p.status === 'active') ?? list[0];
			if (target && window.matchMedia('(min-width: 768px)').matches) { await goto(`/projects/${encodeURIComponent(target.id)}`, { replaceState: true }); return; }
			empty = !target;
		} catch { empty = true; }
	});
</script>

<div class="m-auto max-w-md p-6 text-center text-sm text-neutral-600 dark:text-neutral-300">
	<h2 class="mb-2 text-lg font-bold">연구 프로젝트</h2>
	<p>{empty ? '아직 프로젝트가 없어요. 왼쪽 ＋로 만들어 보세요. ' : ''}읽다가 근거로 삼을 문장을 프로젝트에 모아 두세요. 왼쪽에서 프로젝트를 고르거나 새로 만들고, 논문 리더에서 문장을 선택해 <b>프로젝트에 근거로</b>를 눌러 담을 수 있어요. 프로젝트는 이 기기에만 저장돼요.</p>
</div>
