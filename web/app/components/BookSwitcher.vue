<script setup lang="ts">
interface Book { file: string; company_name: string; company_tax_id: string; industry: string; entries: number; last_entry_date: string | null; size: number; modified: string | null; active: boolean }
const company = useState('company-name', () => '')
const open = ref(false)
const books = ref<Book[]>([])
const error = ref('')
const busy = ref('')
const creating = ref(false)
const newName = ref('')
const confirmText = ref('')
const deleting = ref<Book | null>(null)
const deleteText = ref('')
const notice = ref('')
const deleteWord = computed(() => (deleting.value ? (deleting.value.company_name.trim() || deleting.value.file) : ''))
const initial = computed(() => (company.value || '衡').slice(0, 1))
const industryName: Record<string, string> = { trading: '買賣業', services: '服務業', restaurant: '餐飲業', manufacturing: '製造業', construction: '營建業' }
const root = ref<HTMLElement | null>(null)

async function toggle() {
  open.value = !open.value
  if (open.value) { error.value = ''; notice.value = ''; deleting.value = null; await loadBooks() }
}
async function loadBooks() {
  try { books.value = await api<Book[]>('/books') } catch (e) { error.value = (e as Error).message }
}
function askDelete(b: Book) { deleting.value = b; deleteText.value = ''; error.value = ''; notice.value = '' }
async function doDelete() {
  if (!deleting.value) return
  error.value = ''
  try {
    notice.value = (await api<{ message: string }>('/books/delete', { method: 'POST', body: { file: deleting.value.file, confirm: deleteText.value } })).message
    deleting.value = null
    await loadBooks()
  } catch (e) { error.value = (e as Error).message }
}
async function switchTo(b: Book) {
  if (b.active) return
  error.value = ''
  try { busy.value = (await api<{ message: string }>('/books/switch', { method: 'POST', body: { file: b.file } })).message }
  catch (e) { error.value = (e as Error).message }
}
async function create() {
  error.value = ''
  try { busy.value = (await api<{ message: string }>('/books/new', { method: 'POST', body: { confirm: confirmText.value, company_name: newName.value } })).message }
  catch (e) { error.value = (e as Error).message }
}
function onDoc(e: MouseEvent) { if (open.value && root.value && !root.value.contains(e.target as Node)) open.value = false }
onMounted(() => document.addEventListener('mousedown', onDoc))
onBeforeUnmount(() => document.removeEventListener('mousedown', onDoc))
</script>

<template>
  <div ref="root" class="switcher">
    <div v-if="open" class="pop">
      <div class="pop-head"><strong>帳本</strong><span class="muted">每本帳是一家公司，資料各自獨立</span></div>
      <p v-if="busy" class="ok" style="margin: .5rem">{{ busy }}</p>
      <template v-else>
        <template v-for="b in books" :key="b.file">
          <div class="book-row">
            <button class="book" :class="{ active: b.active }" @click="switchTo(b)">
              <div class="avatar sm">{{ (b.company_name || '帳').slice(0, 1) }}</div>
              <div class="book-text">
                <div class="book-name">{{ b.company_name || '（未命名）' }}<span v-if="b.active" class="cur">目前</span></div>
                <div class="book-meta">{{ industryName[b.industry] ?? '未選產業' }}・{{ b.entries }} 張傳票{{ b.last_entry_date ? `・到 ${b.last_entry_date}` : '' }}</div>
                <div class="book-file">{{ b.file }}</div>
              </div>
            </button>
            <button v-if="!b.active" class="del" title="刪除這本帳" @click="askDelete(b)">
              <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M3 6h18M8 6V4h8v2M6 6l1 14h10l1-14" /></svg>
            </button>
          </div>
          <div v-if="deleting?.file === b.file" class="pop-del">
            <p>刪除「{{ deleteWord }}」？檔案會移到資料夾裡的 deleted-books，需要時可以搬回來復原。</p>
            <input v-model="deleteText" :placeholder="`輸入「${deleteWord}」確認`">
            <div class="row" style="gap: .4rem">
              <button class="btn sm danger" :disabled="deleteText.trim() !== deleteWord" @click="doDelete">刪除帳本</button>
              <button class="btn ghost sm" @click="deleting = null">取消</button>
            </div>
          </div>
        </template>
        <p v-if="notice" class="ok" style="margin: .5rem; font-size: .78rem; word-break: break-all">{{ notice }}</p>
        <p v-if="error" class="error" style="margin: .5rem">{{ error }}</p>
        <div v-if="!creating" class="pop-foot"><button class="btn ghost sm" @click="creating = true">＋ 新增帳本（另一家公司）</button></div>
        <div v-else class="pop-new">
          <input v-model="newName" placeholder="公司名稱">
          <input v-model="confirmText" placeholder="輸入「建立新帳本」確認">
          <div class="row" style="gap: .4rem">
            <button class="btn sm" :disabled="confirmText !== '建立新帳本'" @click="create">建立並切換</button>
            <button class="btn ghost sm" @click="creating = false">取消</button>
          </div>
          <p class="muted" style="font-size: .75rem; margin: 0">目前的帳本不會變動，之後可以從這裡切換回來。</p>
        </div>
      </template>
    </div>
    <button class="company-card" @click="toggle">
      <div class="avatar">{{ initial }}</div>
      <div class="company-text">
        <div class="company-name">{{ company || '尚未設定公司名稱' }}</div>
        <div class="company-mode"><span class="dot" />切換帳本・資料只在這台電腦</div>
      </div>
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" class="chev"><path d="m7 15 5 5 5-5M7 9l5-5 5 5" /></svg>
    </button>
  </div>
</template>

<style scoped>
.switcher { position: relative; margin-top: 1rem; }
.company-card {
  width: 100%; display: flex; gap: .65rem; align-items: center; padding: .7rem; border-radius: 12px; cursor: pointer; text-align: left; font: inherit; color: inherit;
  background: rgba(255, 255, 255, .04); border: 1px solid rgba(255, 255, 255, .06);
}
.company-card:hover { background: rgba(255, 255, 255, .07); }
.avatar { width: 32px; height: 32px; border-radius: 9px; display: grid; place-items: center; background: #1e2440; color: #c7d2fe; font-weight: 600; flex-shrink: 0; }
.avatar.sm { width: 30px; height: 30px; font-size: .85rem; color: #fff; background: linear-gradient(135deg, #6366f1, #8b5cf6); }
.company-text { min-width: 0; flex: 1; }
.company-name { color: #e2e8f0; font-size: .84rem; font-weight: 500; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.company-mode { color: #6b7591; font-size: .7rem; margin-top: .15rem; display: flex; align-items: center; gap: .35rem; white-space: nowrap; }
.dot { flex-shrink: 0; width: 6px; height: 6px; border-radius: 50%; background: #34d399; box-shadow: 0 0 0 3px rgba(52, 211, 153, .15); }
.chev { color: #94a3b8; flex-shrink: 0; }
.pop {
  position: fixed; bottom: 92px; left: 12px; width: 310px; max-height: calc(100vh - 120px); overflow-y: auto; z-index: 50;
  background: #fff; color: var(--fg, #111827); border-radius: 14px; box-shadow: 0 18px 48px rgba(15, 23, 42, .28); padding: .5rem;
}
.pop-head { display: flex; flex-direction: column; padding: .45rem .55rem .6rem; border-bottom: 1px solid #f0f1f5; margin-bottom: .35rem; }
.pop-head .muted { font-size: .75rem; }
.book { width: 100%; display: flex; gap: .6rem; align-items: flex-start; padding: .55rem; border-radius: 10px; border: 0; background: none; cursor: pointer; text-align: left; font: inherit; color: inherit; }
.book:hover { background: #f5f7ff; }
.book-row { display: flex; align-items: center; gap: .2rem; }
.book-row .book { flex: 1; min-width: 0; }
.del { flex-shrink: 0; border: 0; background: none; color: #9ca3af; cursor: pointer; padding: .4rem; border-radius: 8px; display: grid; place-items: center; }
.del:hover { color: #dc2626; background: #fef2f2; }
.pop-del { margin: .1rem .4rem .5rem; padding: .6rem; border-radius: 10px; background: #fef2f2; display: flex; flex-direction: column; gap: .45rem; }
.pop-del p { margin: 0; font-size: .78rem; color: #7f1d1d; }
.pop-del input { width: 100%; box-sizing: border-box; }
.btn.danger { background: #dc2626; border-color: #dc2626; color: #fff; }
.btn.danger:disabled { opacity: .45; }
.book.active { background: #eef2ff; cursor: default; }
.book-text { min-width: 0; }
.book-file, .book-name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.book-name { font-weight: 600; font-size: .88rem; }
.cur { font-size: .68rem; font-weight: 500; background: var(--primary); color: #fff; border-radius: 99px; padding: .05rem .45rem; margin-left: .4rem; }
.book-meta { font-size: .75rem; color: #6b7280; margin-top: .1rem; }
.book-file { font-size: .7rem; color: #9ca3af; font-family: ui-monospace, monospace; }
.pop-foot { border-top: 1px solid #f0f1f5; margin-top: .35rem; padding: .5rem .3rem .2rem; }
.pop-new { border-top: 1px solid #f0f1f5; margin-top: .35rem; padding: .55rem .4rem .3rem; display: flex; flex-direction: column; gap: .45rem; }
.pop-new input { width: 100%; box-sizing: border-box; }
</style>
