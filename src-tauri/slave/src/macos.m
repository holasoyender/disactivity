#import <Cocoa/Cocoa.h>

// Entry point used by the macOS slave binary. It creates a hidden off-screen
// window whose title matches the executable name and runs the AppKit event loop.
// Having a regular NSApplication registered with the WindowServer makes the
// process show up in NSWorkspace.runningApplications (with its .app bundle URL),
// which is what Discord scans for game detection on macOS.
void disactivity_slave_run(const char *name) {
    @autoreleasepool {
        NSApplication *app = [NSApplication sharedApplication];
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];

        NSString *title = name ? [NSString stringWithUTF8String:name] : @"DisactivitySlave";
        if (!title) {
            title = @"DisactivitySlave";
        }

        // Same idea as the Windows helper: a tiny off-screen window that is
        // still registered as a real application window.
        NSRect frame = NSMakeRect(-32000.0, -32000.0, 1.0, 1.0);
        NSWindow *window = [[NSWindow alloc] initWithContentRect:frame
                                                      styleMask:NSWindowStyleMaskBorderless
                                                        backing:NSBackingStoreBuffered
                                                          defer:NO];
        if (window) {
            [window setTitle:title];
            [window setReleasedWhenClosed:NO];
            [window setIgnoresMouseEvents:YES];
            [window orderFrontRegardless];
        }

        [app run];
    }
}
