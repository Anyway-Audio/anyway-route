/* SPDX-License-Identifier: AGPL-3.0-or-later
 * Copyright (C) 2026 Chase Fiore
 *
 * A stand-in for the Anyway app (apps/desktop, feat/desktop-app) so that the packages can be
 * built and tried before it lands. It links what the real app links (GTK 3, WebKitGTK 4.1)
 * and loads the tray library the way Tauri does, at run time; it does nothing else.
 *   anyway-desktop --version     prints "anyway-desktop VERSION"
 *   anyway-desktop --self-test   needs a display: makes a window with a web view, finds the
 *                                tray library, exits 0
 *   anyway-desktop               a window on the engine's page at 127.0.0.1:8080
 * Not part of any release: packaging/desktop/stub/build.sh builds it, the .spec's --with stub.
 */
#include <dlfcn.h>
#include <gtk/gtk.h>
#include <stdio.h>
#include <string.h>
#include <webkit2/webkit2.h>

#ifndef VERSION
#define VERSION "0.0.0"
#endif

static const char *tray_libs[] = {"libayatana-appindicator3.so.1", "libappindicator3.so.1", NULL};

static const char *find_tray(void) {
  for (int i = 0; tray_libs[i]; i++) {
    void *h = dlopen(tray_libs[i], RTLD_NOW);
    if (h) return tray_libs[i];
  }
  return NULL;
}

int main(int argc, char **argv) {
  if (argc > 1 && !strcmp(argv[1], "--version")) {
    puts("anyway-desktop " VERSION);
    return 0;
  }
  int self_test = argc > 1 && !strcmp(argv[1], "--self-test");
  if (!gtk_init_check(&argc, &argv)) {
    fputs("anyway-desktop: no display\n", stderr);
    return 2;
  }
  const char *tray = find_tray();
  if (!tray) {
    fputs("anyway-desktop: no tray library (libayatana-appindicator3)\n", stderr);
    return 3;
  }
  GtkWidget *win = gtk_window_new(GTK_WINDOW_TOPLEVEL);
  gtk_window_set_title(GTK_WINDOW(win), "Anyway");
  GtkWidget *view = webkit_web_view_new();
  gtk_container_add(GTK_CONTAINER(win), view);
  if (self_test) {
    printf("anyway-desktop: GTK %u.%u, WebKitGTK %u.%u.%u, tray %s\n", gtk_get_major_version(),
           gtk_get_minor_version(), webkit_get_major_version(), webkit_get_minor_version(),
           webkit_get_micro_version(), tray);
    return 0;
  }
  webkit_web_view_load_uri(WEBKIT_WEB_VIEW(view), "http://127.0.0.1:8080/");
  g_signal_connect(win, "destroy", G_CALLBACK(gtk_main_quit), NULL);
  gtk_widget_show_all(win);
  gtk_main();
  return 0;
}
