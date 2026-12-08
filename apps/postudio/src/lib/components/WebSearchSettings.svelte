<script lang="ts">
	import { onMount } from 'svelte';

	type KeyState = { configured: boolean; last4?: string };
	let keyInfo = $state<KeyState | null>(null);
	let apiKey = $state('');
	let busy = $state(false);
	let message = $state('');
	let problem = $state('');

	const JSON_HEADERS = { 'Content-Type': 'application/json' };
	const reasons: Record<string, string> = {
		rejected: '키가 거부됐어요. 복사한 키가 맞는지, 구독이 켜져 있는지 확인해 주세요.',
		rate_limited: '요청 한도에 걸렸어요. 잠시 뒤에 다시 시도해 주세요.',
		unreachable: 'Brave 서버에 연결하지 못했어요. 인터넷 연결을 확인해 주세요.'
	};

	async function refresh() {
		try {
			const response = await fetch('/api/settings/web-search');
			if (response.ok) keyInfo = (await response.json()) as KeyState;
		} catch { /* The card stays in its loading state; saving still reports its own errors. */ }
	}
	onMount(() => void refresh());

	async function save() {
		busy = true; message = ''; problem = '';
		try {
			const response = await fetch('/api/settings/web-search', { method: 'PUT', headers: JSON_HEADERS, body: JSON.stringify({ apiKey }) });
			if (response.status === 422) { problem = '키 형식이 맞지 않아요. 영문·숫자·-·_ 만 들어 있는 한 줄이어야 해요.'; return; }
			if (!response.ok) { problem = '키를 저장하지 못했어요.'; return; }
			keyInfo = (await response.json()) as KeyState; apiKey = '';
			await test();
		} catch { problem = '키를 저장하지 못했어요.'; }
		finally { busy = false; }
	}
	async function test() {
		message = ''; problem = '';
		try {
			const response = await fetch('/api/settings/web-search/test', { method: 'POST', headers: JSON_HEADERS, body: '{}' });
			const result = (await response.json()) as { ok?: boolean; reason?: string };
			if (result.ok) message = '검색이 잘 돼요. 새로 보내는 채팅부터 웹 검색을 쓸 수 있어요.';
			else problem = reasons[result.reason ?? 'unreachable'] ?? reasons.unreachable;
		} catch { problem = reasons.unreachable; }
	}
	async function remove() {
		busy = true; message = ''; problem = '';
		try {
			const response = await fetch('/api/settings/web-search', { method: 'DELETE', headers: JSON_HEADERS });
			if (response.ok) { keyInfo = (await response.json()) as KeyState; message = '키를 지웠어요.'; } else problem = '키를 지우지 못했어요.';
		} catch { problem = '키를 지우지 못했어요.'; }
		finally { busy = false; }
	}
</script>

<section id="web-search-h" class="settings-card flex flex-col gap-3" aria-labelledby="web-search-title">
	<h2 id="web-search-title" class="text-[22px] font-semibold tracking-tight">웹 검색</h2>
	<p class="text-sm text-neutral-600 dark:text-neutral-300">
		Brave Search API 키를 등록하면 채팅이 인터넷에서 GitHub, 프로젝트 페이지, 영상, 문서를 찾아요. 키는 이 기기에만 저장되고 화면에는 다시 보이지 않아요. 검색할 때는 검색어만 Brave로 보내요.
	</p>
	<p class="text-sm" role="status">
		상태: {keyInfo === null ? '확인 중…' : keyInfo.configured ? `등록됨 (…${keyInfo.last4})` : '등록 안 됨 — 지금은 논문 검색만 쓸 수 있어요'}
	</p>
	<form class="flex flex-wrap items-center gap-2" onsubmit={(event) => { event.preventDefault(); void save(); }}>
		<input
			type="password" autocomplete="off" spellcheck="false" aria-label="Brave Search API 키" placeholder="Brave Search API 키 붙여넣기"
			bind:value={apiKey} class="min-h-10 min-w-64 flex-1 rounded-xl border border-neutral-300 bg-transparent px-3 text-sm dark:border-neutral-700"
		/>
		<button type="submit" disabled={busy || !apiKey.trim()} class="min-h-10 rounded-xl border border-neutral-300 px-4 text-sm font-medium disabled:opacity-40 dark:border-neutral-700">저장하고 확인</button>
		{#if keyInfo?.configured}
			<button type="button" disabled={busy} onclick={() => void test()} class="min-h-10 rounded-xl border border-neutral-300 px-4 text-sm disabled:opacity-40 dark:border-neutral-700">다시 확인</button>
			<button type="button" disabled={busy} onclick={() => void remove()} class="min-h-10 rounded-xl px-3 text-sm text-red-700 disabled:opacity-40 dark:text-red-300">키 지우기</button>
		{/if}
	</form>
	{#if message}<p role="status" class="text-sm text-green-700 dark:text-green-300">{message}</p>{/if}
	{#if problem}<p role="alert" class="text-sm text-red-700 dark:text-red-300">{problem}</p>{/if}

	<details class="rounded-xl border border-neutral-200 p-3 text-sm dark:border-neutral-800">
		<summary class="cursor-pointer font-medium">키 발급 방법</summary>
		<ol class="mt-3 flex list-decimal flex-col gap-2 pl-5 leading-relaxed">
			<li><a class="underline" href="https://brave.com/search/api/" target="_blank" rel="noopener noreferrer">brave.com/search/api</a>에서 <b>Get started</b>를 눌러 계정을 만들어요(이메일 인증).</li>
			<li>대시보드(<a class="underline" href="https://api-dashboard.search.brave.com" target="_blank" rel="noopener noreferrer">api-dashboard.search.brave.com</a>)의 <b>Subscriptions</b>에서 <b>Search</b> 요금제를 골라요. 무료 한도가 있는 요금제도 있지만 결제 수단 등록을 요구할 수 있어요.</li>
			<li><b>API Keys</b> 메뉴에서 <b>Add API Key</b>를 눌러 새 키를 만들고, 만든 키를 복사해요.</li>
			<li>위 입력칸에 붙여넣고 <b>저장하고 확인</b>을 눌러요. “검색이 잘 돼요”가 나오면 끝이에요.</li>
		</ol>
		<p class="mt-3 text-neutral-600 dark:text-neutral-300">요금제와 한도, 화면 이름은 Brave가 바꿀 수 있어요. 달라 보이면 Brave 대시보드의 안내를 따라 주세요. 한도를 넘으면 채팅은 웹 검색 없이 답해요. 키가 유출됐다면 대시보드에서 지우고 새로 만든 뒤 여기서 바꿔 주세요.</p>
	</details>
</section>
