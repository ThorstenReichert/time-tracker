<script setup lang="ts">
// The Statistics view. For now its only section is the task totals (R26): every active task
// with its all-time raw total, grouped by client and project, in the order the backend gives
// (tt-core read::task_totals). Every client and project section starts collapsed on each
// visit; a reload keeps what is open. R20's range statistics join this view later.
import { computed, onUnmounted, reactive, ref } from "vue";
import { listen } from "@tauri-apps/api/event";
import { commands, type TaskTotalsClientDto } from "../bindings";
import { call, errorMessage } from "../lib/api";
import { decimalMark, formatHours } from "../lib/format";
import { useCatalogStore } from "../stores/catalog";

const catalog = useCatalogStore();
const mark = computed(() => decimalMark(catalog.catalog?.settings.decimalSeparator ?? "auto"));
const hours = (seconds: number) => formatHours(seconds, mark.value);

const clients = ref<TaskTotalsClientDto[] | null>(null);
const loadError = ref<string | null>(null);

// Each load is numbered, so a slower answer to an earlier load can't replace a newer one.
let lastLoad = 0;
async function load() {
  const asked = ++lastLoad;
  try {
    const result = await call(commands.getTaskTotals());
    if (asked !== lastLoad) return;
    clients.value = result;
    loadError.value = null;
  } catch (e) {
    if (asked !== lastLoad) return;
    loadError.value = errorMessage(e);
  }
}
void load();

/** The open sections, by `c<client id>` and `p<project id>`; none on each visit (R26). */
const open = reactive(new Set<string>());
const isOpen = (key: string) => open.has(key);
function toggle(key: string) {
  if (open.has(key)) open.delete(key);
  else open.add(key);
}

// A running entry counts up to now (R26), so the totals are reloaded once a minute.
const running = computed(
  () => clients.value?.some((c) => c.projects.some((p) => p.tasks.some((t) => t.running))) ?? false,
);
const timer = setInterval(() => {
  if (running.value) void load();
}, 60_000);

const unlisten = listen("data-changed", () => void load());
onUnmounted(() => {
  clearInterval(timer);
  void unlisten.then((stop) => stop());
});
</script>

<template>
  <div class="view">
    <h2>Statistics</h2>
    <h3>Task totals</h3>
    <p v-if="loadError !== null" class="error">{{ loadError }}</p>
    <p v-if="clients !== null && clients.length === 0" class="muted">No tasks yet.</p>

    <section v-for="client in clients ?? []" :key="client.id" class="client" :data-client="client.name">
      <button
        type="button"
        class="toggle client-toggle"
        :aria-expanded="isOpen(`c${client.id}`)"
        @click="toggle(`c${client.id}`)"
      >
        <span class="client-name">{{ client.name }}</span>
      </button>
      <template v-if="isOpen(`c${client.id}`)">
        <div v-for="project in client.projects" :key="project.id" class="project" :data-project="project.name">
          <button
            type="button"
            class="toggle project-toggle"
            :aria-expanded="isOpen(`p${project.id}`)"
            @click="toggle(`p${project.id}`)"
          >
            <span class="project-name">{{ project.name }}</span>
          </button>
          <table v-if="isOpen(`p${project.id}`)" class="tasks">
            <tbody>
              <tr v-for="task in project.tasks" :key="task.id" class="task" :data-task="task.name">
                <td class="name">
                  <span class="task-name">{{ task.name }}</span>
                  <span v-if="task.running" class="running">running</span>
                </td>
                <td class="num hours">{{ hours(task.seconds) }}</td>
              </tr>
            </tbody>
          </table>
        </div>
      </template>
    </section>
  </div>
</template>

<style scoped>
.error {
  color: var(--error-text);
}
h3 {
  margin: 0 0 0.75rem;
}
.client {
  border: 1px solid var(--p-content-border-color);
  border-radius: var(--p-content-border-radius, 6px);
  padding: 0.25rem 0.75rem;
  margin-bottom: 0.75rem;
}
.toggle {
  display: flex;
  align-items: center;
  gap: 0.5rem;
  width: 100%;
  padding: 0.25rem 0;
  border: none;
  background: none;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
}
.toggle:focus-visible {
  outline: 2px solid var(--p-primary-color);
  outline-offset: 2px;
}
/* The chevron is decoration: drawn here with empty alt text, so the button's text and
   accessible name are the section's name alone. */
.toggle::before {
  content: "▸" / "";
  width: 1rem;
  color: var(--p-text-muted-color);
}
.toggle[aria-expanded="true"]::before {
  content: "▾" / "";
}
.client-name {
  font-size: 1.1rem;
  font-weight: 600;
}
.project {
  margin-left: 1.25rem;
  border-top: 1px solid var(--p-content-border-color);
}
.tasks {
  width: calc(100% - 1.5rem);
  margin-left: 1.5rem;
  border-collapse: collapse;
}
td {
  padding: 0.25rem 0.5rem;
  border-top: 1px solid var(--p-content-border-color);
}
.name {
  text-align: left;
}
.num {
  text-align: right;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
  width: 6rem;
}
.running {
  margin-left: 0.75rem;
  font-size: 0.8rem;
  font-weight: 600;
  color: var(--p-primary-color);
}
.running::before {
  content: "● ";
}
</style>
