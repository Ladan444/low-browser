/* Native engine runtime probe: not linked to WebKit and never mutates the OS. */
#define _POSIX_C_SOURCE 200809L
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>

typedef unsigned int (*version_fn)(void);

int main(void) {
    void *lib = dlopen("libwebkit2gtk-4.1.so.0", RTLD_NOW | RTLD_LOCAL);
    if (!lib) {
        fputs("LOW: WebKitGTK 4.1 runtime not available; no system changes made.\n", stderr);
        return EXIT_FAILURE;
    }
    version_fn major = (version_fn)dlsym(lib, "webkit_get_major_version");
    version_fn minor = (version_fn)dlsym(lib, "webkit_get_minor_version");
    if (!major || !minor || major() != 2 || minor() < 38) {
        fputs("LOW: recognized WebKitGTK 2.38+ runtime required; no system changes made.\n", stderr);
        dlclose(lib);
        return EXIT_FAILURE;
    }
    int typed = minor() >= 40 &&
        dlsym(lib, "webkit_web_view_call_async_javascript_function") &&
        dlsym(lib, "webkit_web_view_call_async_javascript_function_finish");
    puts(typed ? "modern-staging" : "legacy");
    dlclose(lib);
    return EXIT_SUCCESS;
}
