import { afterEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { emit } from "@tauri-apps/api/event";
import type { TaskTotalsClientDto } from "../bindings";
import { useCatalogStore } from "../stores/catalog";
import { deferred, fakeBackend, uiError } from "../test/backend";
import { catalog } from "../test/fixtures";
import { mountInApp } from "../test/mount";
import { clickButton } from "../test/page";
import StatisticsView from "./StatisticsView.vue";

/** The backend's answer, already in the R26 order (tt-core sorts it). */
const totals: TaskTotalsClientDto[] = [
  {
    id: 2,
    name: "Acme",
    projects: [
      { id: 2, name: "API", tasks: [{ id: 5, name: "Spec", seconds: 3600, running: true }] },
      {
        id: 1,
        name: "Web",
        tasks: [
          { id: 2, name: "Build", seconds: 900, running: false },
          { id: 1, name: "Review", seconds: 5400, running: false },
          { id: 4, name: "Alpha", seconds: 0, running: false },
        ],
      },
    ],
  },
  { id: 1, name: "Beta", projects: [{ id: 3, name: "Ops", tasks: [{ id: 6, name: "Run", seconds: 360, running: false }] }] },
];

async function view(answer: TaskTotalsClientDto[] = totals) {
  const backend = fakeBackend({ get_task_totals: () => answer });
  const wrapper = mountInApp(StatisticsView);
  useCatalogStore().catalog = { ...catalog, settings: { ...catalog.settings, decimalSeparator: "dot" } };
  await flushPromises();
  const tasks = () => wrapper.findAll(".task").map((t) => [t.get(".task-name").text(), t.get(".hours").text()]);
  const projects = () => wrapper.findAll(".project-name").map((p) => p.text());
  return { backend, wrapper, tasks, projects };
}

afterEach(() => {
  vi.useRealTimers();
});

describe("StatisticsView", () => {
  it("shows the task totals collapsed, client by client (R26)", async () => {
    const { wrapper, projects, tasks } = await view();
    expect(wrapper.get("h2").text()).toBe("Statistics");
    expect(wrapper.get("h3").text()).toBe("Task totals");
    expect(wrapper.findAll(".client-name").map((c) => c.text())).toEqual(["Acme", "Beta"]);
    expect(wrapper.findAll(".client-toggle").map((b) => b.attributes("aria-expanded"))).toEqual(["false", "false"]);
    expect(projects()).toEqual([]);
    expect(tasks()).toEqual([]);
  });

  it("expands a client, then a project, with tasks in the backend's order (R26)", async () => {
    const { wrapper, projects, tasks } = await view();
    await clickButton("Acme");
    expect(wrapper.get(".client-toggle").attributes("aria-expanded")).toBe("true");
    expect(projects()).toEqual(["API", "Web"]);
    expect(tasks()).toEqual([]);

    await clickButton("Web");
    const projectToggles = () => wrapper.findAll(".project-toggle").map((b) => b.attributes("aria-expanded"));
    expect(projectToggles()).toEqual(["false", "true"]);
    expect(tasks()).toEqual([
      ["Build", "0.25"],
      ["Review", "1.50"],
      ["Alpha", "0.00"],
    ]);

    // Collapsing the client hides its projects again.
    await clickButton("Acme");
    expect(projects()).toEqual([]);
  });

  it("marks the running task (R26)", async () => {
    const { wrapper } = await view();
    await clickButton("Acme");
    await clickButton("API");
    const spec = wrapper.get("[data-task='Spec']");
    expect(spec.get(".running").text()).toBe("running");
    expect(spec.get(".hours").text()).toBe("1.00");
    expect(wrapper.findAll(".running")).toHaveLength(1);
  });

  it("reloads on data-changed and keeps the open sections open, by section (R26)", async () => {
    const { backend, tasks, projects } = await view();
    await clickButton("Acme");
    await clickButton("Web");
    // API is gone (e.g. archived), so Web moves up: it stays open, and nothing else opens.
    const [acme, beta] = totals;
    const web = acme!.projects[1]!;
    backend.handlers.get_task_totals = () => [
      { ...acme!, projects: [{ ...web, tasks: [{ ...web.tasks[1]!, seconds: 7200 }] }] },
      beta!,
    ];
    await emit("data-changed");
    await flushPromises();
    expect(backend.called("get_task_totals")).toHaveLength(2);
    expect(projects()).toEqual(["Web"]);
    expect(tasks()).toEqual([["Review", "2.00"]]);
  });

  it("keeps the newest answer when an earlier load answers last", async () => {
    const { backend, tasks } = await view();
    await clickButton("Beta");
    await clickButton("Ops");
    const [, beta] = totals;
    const ops = beta!.projects[0]!;
    const answer = (seconds: number) => [{ ...beta!, projects: [{ ...ops, tasks: [{ ...ops.tasks[0]!, seconds }] }] }];
    const slow = deferred<TaskTotalsClientDto[]>();
    backend.handlers.get_task_totals = () => slow.promise;
    await emit("data-changed");
    backend.handlers.get_task_totals = () => answer(7200);
    await emit("data-changed");
    await flushPromises();
    expect(tasks()).toEqual([["Run", "2.00"]]);
    slow.resolve(answer(3600));
    await flushPromises();
    expect(tasks()).toEqual([["Run", "2.00"]]);
  });

  it("starts collapsed on every visit (R26)", async () => {
    fakeBackend({ get_task_totals: () => totals });
    // One Pinia for both visits, as in the app: nothing may carry the open sections over.
    const pinia = createPinia();
    setActivePinia(pinia);
    const visit = async () => {
      const wrapper = mount(StatisticsView, { attachTo: document.body, global: { plugins: [pinia] } });
      await flushPromises();
      return wrapper;
    };
    const first = await visit();
    await clickButton("Acme", first);
    expect(first.findAll(".project-name")).toHaveLength(2);
    first.unmount();

    const second = await visit();
    expect(second.findAll(".client-toggle").map((b) => b.attributes("aria-expanded"))).toEqual(["false", "false"]);
    expect(second.findAll(".project-name")).toEqual([]);
    second.unmount();
  });

  it("reloads once a minute while a task runs (R26)", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    const { backend } = await view();
    await vi.advanceTimersByTimeAsync(60_000);
    await flushPromises();
    expect(backend.called("get_task_totals")).toHaveLength(2);
  });

  it("doesn't reload by the minute while nothing runs", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    const idle = totals.map((c) => ({
      ...c,
      projects: c.projects.map((p) => ({ ...p, tasks: p.tasks.map((t) => ({ ...t, running: false })) })),
    }));
    const { backend } = await view(idle);
    await vi.advanceTimersByTimeAsync(60_000);
    await flushPromises();
    expect(backend.called("get_task_totals")).toHaveLength(1);
  });

  it("says so when there are no tasks", async () => {
    const { wrapper } = await view([]);
    expect(wrapper.text()).toContain("No tasks yet.");
  });

  it("says why the totals can't be loaded", async () => {
    fakeBackend({
      get_task_totals: () => {
        throw uiError("The database can't be read");
      },
    });
    const wrapper = mountInApp(StatisticsView);
    await flushPromises();
    expect(wrapper.get(".error").text()).toBe("The database can't be read");
    expect(wrapper.text()).not.toContain("No tasks yet.");
  });
});
