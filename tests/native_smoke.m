// Own-window smoke test: native actions, background dock and focus restoration.
#import "../native/macos.m"
#include <assert.h>

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(100,100,1000,700)
            styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskMiniaturizable backing:NSBackingStoreBuffered defer:NO];
        window.title = kIvritWindowTitle;
        [window makeKeyAndOrderFront:nil];
        ivrit_init();
        // Exercise implementation directly; public entry points are deferred
        // to avoid re-entering the host event handler.
        ivrit_build_ui();
        assert(ivrit_notification_status() == 0);
        uint64_t oldRequest = ivrit_begin_notification();
        uint64_t newRequest = ivrit_begin_notification();
        ivrit_finish_notification(oldRequest, -1);
        assert(ivrit_notification_status() == 0);
        ivrit_finish_notification(newRequest, 1);
        assert(ivrit_notification_status() == 1);
        ivrit_finish_notification(oldRequest, -1);
        assert(ivrit_notification_status() == 1);
        newRequest = ivrit_begin_notification();
        assert(ivrit_notification_status() == 0);
        ivrit_finish_notification(newRequest, -1);
        assert(ivrit_notification_status() == -1);
        assert(ivrit_poll_action() == 0);
        assert(s_target != nil);
        assert(s_dockPanel.contentView.trackingAreas.count == 1);
        assert(s_menuPanel.contentView.trackingAreas.count == 1);
        assert(!s_dockPanel.hidesOnDeactivate);
        ivrit_hide_main_now();
        s_dockInside = 1;
        ivrit_sync_menu();
        assert(s_menuPanel.isVisible); // closing main must never strand the app
        NSButton *read = (NSButton *)s_menuPanel.contentView.subviews.firstObject.subviews.firstObject;
        assert(read.target != nil);
        [read performClick:nil];
        assert(ivrit_pop_action() == IVRIT_ACTION_READ);
        assert(window.isVisible);
        NSInteger level = window.level;
        ivrit_focus_now(1);
        assert(s_backdropPanels.count == NSScreen.screens.count);
        assert(window.level > s_backdropPanels.firstObject.level);
        assert(s_dockPanel.level > window.level);
        NSRect originalFrame = window.frame;
        ivrit_compact_now(1);
        assert(window.frame.size.width < originalFrame.size.width);
        ivrit_compact_now(0);
        assert(NSEqualRects(originalFrame,window.frame));
        ivrit_focus_now(0);
        assert(s_backdropPanels == nil);
        assert(window.level == level);
        // Minimize must remove blur synchronously, without a Rune poll/frame.
        ivrit_focus_now(1);
        assert(s_backdropPanels.firstObject.ignoresMouseEvents);
        [window miniaturize:nil];
        // AppKit delivers the minimize lifecycle on its run loop (the real
        // host owns that loop). Pump only this standalone test, never the bridge.
        NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:2];
        while (s_backdropActive && deadline.timeIntervalSinceNow > 0) {
            [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
        }
        assert(!s_backdropActive);
        assert(s_backdropPanels == nil);
        assert(window.level == level);
        assert(ivrit_pop_action() == 9);
        [window deminiaturize:nil];
        assert(s_backdropPanels == nil); // Restoring the window does not trap the desktop again.
        ivrit_focus_now(1);
        [NSNotificationCenter.defaultCenter postNotificationName:NSApplicationWillHideNotification object:NSApp];
        assert(s_backdropPanels == nil);
        assert(ivrit_pop_action() == 9);
        ivrit_focus_now(1);
        [NSNotificationCenter.defaultCenter postNotificationName:NSApplicationDidResignActiveNotification object:NSApp];
        assert(s_backdropPanels == nil);
        assert(ivrit_pop_action() == 9);
        [window orderOut:nil];
        [s_dockPanel orderOut:nil];
        [s_menuPanel orderOut:nil];
        puts("Native dock, hidden-window reopening, action queue, compact sizing, and focus restoration passed.");
    }
    return 0;
}
