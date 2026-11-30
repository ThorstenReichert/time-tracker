import { createRouter, createWebHashHistory } from "vue-router";
import TodayView from "./views/TodayView.vue";
import OverviewView from "./views/OverviewView.vue";
import StatisticsView from "./views/StatisticsView.vue";
import ClientsView from "./views/ClientsView.vue";
import ArchiveView from "./views/ArchiveView.vue";
import SettingsView from "./views/SettingsView.vue";

// Hash history: the page is served as a file by Tauri, so there is no server to rewrite paths.
export const router = createRouter({
  history: createWebHashHistory(),
  routes: [
    { path: "/", name: "today", component: TodayView, meta: { title: "Today" } },
    { path: "/overview", name: "overview", component: OverviewView, meta: { title: "Daily overview" } },
    { path: "/statistics", name: "statistics", component: StatisticsView, meta: { title: "Statistics" } },
    { path: "/clients", name: "clients", component: ClientsView, meta: { title: "Clients & projects" } },
    { path: "/archive", name: "archive", component: ArchiveView, meta: { title: "Archive" } },
    { path: "/settings", name: "settings", component: SettingsView, meta: { title: "Settings" } },
  ],
});

/** The main window's navigation, in this order (spec §2 "Windows", amended by R26). */
export const navigation = [
  { to: "/", label: "Today" },
  { to: "/overview", label: "Daily overview" },
  { to: "/statistics", label: "Statistics" },
  { to: "/clients", label: "Clients & projects" },
  { to: "/archive", label: "Archive" },
  { to: "/settings", label: "Settings" },
];
