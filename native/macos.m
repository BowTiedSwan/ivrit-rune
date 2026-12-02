//! native/macos.m — Objective-C AppKit bridge for Ivrit (Rune app).
//!
//! Owns, on the right edge of the main screen:
//!   * an icon-only floating "dock" panel with a Hebrew alef ("א"),
//!   * a hover/pinned expanded native dark menu
//!     (Read / Review / Sessions / Pause 30m / 60m / 90m / Resume / Quit),
//!   * per-display non-activating focus-backdrop panels (NSVisualEffectView with
//!     a behind-window dark blur) with the Rune window raised a level above.
//!
//! Commands cross the C ABI (see src/platform.rs ivrit_* declarations):
//!   * ivrit_init() / ivrit_available() / ivrit_poll_action()
//!   * ivrit_focus(on)  — backdrop blur behind the Rune window, restore on off
//!   * ivrit_hide_main()
//!   * ivrit_notify(title, body) — UNUserNotificationCenter; returns 1 only when
//!     notifications are actually authorized (cached status, refreshed async on
//!     init / request / each notify). Needs a bundle: a bare binary is a no-op.
//!   * ivrit_request_notifications() — only called on explicit user action.
//!   * ivrit_notifications_authorized() — cached authorization for the caller's
//!     warning-first invariant checks.
//!   * ivrit_begin_choose_decks() / ivrit_poll_choose_decks() for non-modal
//!     selection; poll returns malloc'd JSON freed through ivrit_free_string().
//!
//! Threading model: no threads of our own. The host main thread polls once a
//! second; ivrit_poll_action() schedules maintenance and pops the action queue.
//! The host event loop owns event dispatch; never pump it recursively here.

#import <Cocoa/Cocoa.h>
#import <Foundation/Foundation.h>
#import <os/lock.h>
#import <string.h>
#import <stdlib.h>
#import <stdatomic.h>
#import <UserNotifications/UserNotifications.h>

#pragma mark - Constants

/// Window lookup is by title, never by localized class or view names.
static NSString *const kIvritWindowTitle = @"Ivrit — Hebrew, in context";
static NSString *const kDockGlyph = @"א";

static const CGFloat kDockSize = 34.0;
static const CGFloat kDockMargin = 6.0;
static const CGFloat kMenuWidth = 176.0;
static const CGFloat kMenuButtonHeight = 28.0;
static const CGFloat kMenuPadding = 6.0;
static const NSTimeInterval kMenuHideGrace = 0.6;

/// Action codes, mirrored one-to-one from the Rust enum in src/platform.rs.
enum {
    IVRIT_ACTION_NONE     = 0,
    IVRIT_ACTION_READ     = 1,
    IVRIT_ACTION_REVIEW   = 2,
    IVRIT_ACTION_SESSIONS = 3,
    IVRIT_ACTION_PAUSE30  = 4,
    IVRIT_ACTION_PAUSE60  = 5,
    IVRIT_ACTION_PAUSE90  = 6,
    IVRIT_ACTION_RESUME   = 7,
    IVRIT_ACTION_QUIT     = 8,
};

#pragma mark - State

static int s_uiReady = 0;          // dock + menu built (main thread only)
static atomic_int s_initialized = 0;
static atomic_int s_maintenancePending = 0;
static int s_backdropActive = 0;
static int s_dockInside = 0;       // pointer over the dock panel
static int s_menuInside = 0;       // pointer over the menu panel
static int s_pinned = 0;           // dock click toggles: menu stays open
static NSDate *s_menuHideAt = nil; // grace period before hover-exit hides menu

static NSPanel *s_dockPanel = nil;
static NSPanel *s_menuPanel = nil;

static NSMutableArray<NSPanel *> *s_backdropPanels = nil;
static NSWindow *s_runeWindow = nil;               // window raised during focus
static NSInteger s_runeSavedLevel = 0;
static int s_runeLevelSaved = 0;
static NSRunningApplication *s_prevFrontApp = nil; // restore target on dismiss
static int s_mainHidden = 0;                       // set by ivrit_hide_main
static NSRect s_fullWindowFrame;
static NSSize s_fullWindowMinimum;
static int s_compact = 0;

// Notification authorization cache: -1 unknown, 0 denied/not asked, 1 granted.
static atomic_int s_notifAuthorized = -1;
// Guard status and generation together so an older callback cannot overwrite a
// newer request's result. Acceptance is not proof of visible delivery.
static os_unfair_lock s_notifLock = OS_UNFAIR_LOCK_INIT;
static uint64_t s_notifGeneration = 0;
static int s_notifStatus = 0;
static id s_target = nil; // NSControl targets are weak; retain for the app lifetime.
static NSMutableArray *s_focusObservers = nil;

static uint64_t ivrit_begin_notification(void) {
    os_unfair_lock_lock(&s_notifLock);
    uint64_t generation = ++s_notifGeneration;
    s_notifStatus = 0;
    os_unfair_lock_unlock(&s_notifLock);
    return generation;
}

static void ivrit_finish_notification(uint64_t generation, int status) {
    os_unfair_lock_lock(&s_notifLock);
    if (generation == s_notifGeneration) s_notifStatus = status;
    os_unfair_lock_unlock(&s_notifLock);
}

#define kQueueCapacity 32
static int s_queue[kQueueCapacity];
static int s_queueHead = 0;
static int s_queueCount = 0;
static os_unfair_lock s_queueLock = OS_UNFAIR_LOCK_INIT;

#pragma mark - Action queue

static void ivrit_push_action(int action) {
    if (action <= IVRIT_ACTION_NONE) return;
    os_unfair_lock_lock(&s_queueLock);
    if (s_queueCount >= kQueueCapacity) {
        s_queueHead = (s_queueHead + 1) % kQueueCapacity; // drop oldest
        s_queueCount--;
    }
    s_queue[(s_queueHead + s_queueCount) % kQueueCapacity] = action;
    s_queueCount++;
    os_unfair_lock_unlock(&s_queueLock);
}

static int ivrit_pop_action(void) {
    os_unfair_lock_lock(&s_queueLock);
    int action = IVRIT_ACTION_NONE;
    if (s_queueCount > 0) {
        action = s_queue[s_queueHead];
        s_queueHead = (s_queueHead + 1) % kQueueCapacity;
        s_queueCount--;
    }
    os_unfair_lock_unlock(&s_queueLock);
    return action;
}

#pragma mark - UI plumbing (forward decls for subclasses)

static void ivrit_sync_menu(void);
static NSWindow *ivrit_find_rune_window(void);
static void ivrit_rebuild_backdrop_if_needed(void);
static void ivrit_install_focus_observers(void);
static void ivrit_cancel_hidden_focus(void);

/// Root view of the dock and menu panels: reports hover state changes.
@interface IvritHoverView : NSView
@end

@implementation IvritHoverView
- (BOOL)acceptsFirstMouse:(NSEvent *)event {
    (void)event;
    return YES; // respond to the click that would first activate us
}

- (void)mouseEntered:(NSEvent *)event {
    (void)event;
    s_dockInside = (self.window == s_dockPanel);
    s_menuInside = (self.window == s_menuPanel);
    s_menuHideAt = nil;
    ivrit_sync_menu();
}

- (void)mouseExited:(NSEvent *)event {
    (void)event;
    if (self.window == s_menuPanel) s_menuInside = 0;
    if (self.window == s_dockPanel) s_dockInside = 0;
    ivrit_sync_menu();
}
@end

/// Borderless panel that still becomes key (so buttons receive clicks) while
/// NonactivatingPanel keeps focus with whichever app window is frontmost.
@interface IvritPanel : NSPanel
@end

@implementation IvritPanel
- (BOOL)canBecomeKeyWindow {
    return YES;
}
@end

/// Backdrop panel: never key, just swallows clicks and blurs the desktop.
@interface IvritBackdropPanel : NSPanel
@end

@implementation IvritBackdropPanel
- (BOOL)canBecomeKeyWindow {
    return NO;
}
@end

/// Target for dock and menu buttons.
@interface IvritTarget : NSObject <UNUserNotificationCenterDelegate>
@end

@implementation IvritTarget
- (void)userNotificationCenter:(UNUserNotificationCenter *)center
      willPresentNotification:(UNNotification *)notification
        withCompletionHandler:(void (^)(UNNotificationPresentationOptions))completion {
    (void)center; (void)notification;
    completion(UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionSound);
}
- (void)menuClicked:(NSButton *)sender {
    int action = (int)sender.tag;
    // Read / Review / Sessions must bring the main window to front before the
    // caller decides whether to also enter focus mode (only Read / Review do).
    if (action == IVRIT_ACTION_READ || action == IVRIT_ACTION_REVIEW ||
        action == IVRIT_ACTION_SESSIONS) {
        if (action != IVRIT_ACTION_SESSIONS && !s_backdropActive) {
            NSRunningApplication *front = [NSWorkspace sharedWorkspace].frontmostApplication;
            if (front != nil && ![front isEqual:[NSRunningApplication currentApplication]]) {
                s_prevFrontApp = front;
            }
        }
        NSWindow *main = ivrit_find_rune_window();
        if (main != nil) [main makeKeyAndOrderFront:nil];
        s_mainHidden = 0;
        [NSApp activateIgnoringOtherApps:YES];
    }
    ivrit_push_action(action);
    s_pinned = 0;
    s_menuInside = 0;
    s_menuHideAt = [NSDate date];
    ivrit_sync_menu();
}

- (void)dockClicked:(NSButton *)sender {
    (void)sender;
    s_pinned = !s_pinned;
    s_menuHideAt = nil;
    if (s_pinned) s_menuInside = 1; // keep menu open despite hover-exit
    ivrit_sync_menu();
}
@end

#pragma mark - Menu visibility

/// Native dark menu: shown on hover or pinned, hidden after a grace period.
static void ivrit_sync_menu(void) {
    if (!s_uiReady || s_menuPanel == nil) return;

    BOOL wantOpen = (s_dockInside || s_menuInside || s_pinned);
    if (wantOpen) {
        NSRect dockFrame = s_dockPanel.frame;
        NSScreen *screen = [NSScreen mainScreen];
        for (NSScreen *candidate in [NSScreen screens]) {
            if (NSPointInRect(dockFrame.origin, candidate.frame)) {
                screen = candidate;
                break;
            }
        }
        NSRect vf = screen.visibleFrame;
        // Vertically centered on the dock, clamped into the visible frame.
        CGFloat menuHeight = kMenuButtonHeight * 8.0 + kMenuPadding * 2.0;
        CGFloat y = dockFrame.origin.y + dockFrame.size.height / 2.0 - menuHeight / 2.0;
        y = MAX(vf.origin.y, y);
        y = MIN(vf.origin.y + vf.size.height - menuHeight, y);
        NSRect menuFrame = NSMakeRect(dockFrame.origin.x - kMenuWidth - kDockMargin, y,
                                      kMenuWidth, menuHeight);
        if (!NSEqualRects(menuFrame, s_menuPanel.frame)) {
            [s_menuPanel setFrame:menuFrame display:YES];
        }
        if (!s_menuPanel.isVisible) [s_menuPanel orderFrontRegardless];
        s_menuHideAt = nil;
    } else if (!wantOpen && s_menuPanel.isVisible) {
        if (s_menuHideAt == nil) {
            s_menuHideAt = [NSDate date];
        } else if (-[s_menuHideAt timeIntervalSinceNow] > kMenuHideGrace) {
            [s_menuPanel orderOut:nil];
            s_menuHideAt = nil;
        }
    }
}

#pragma mark - Dock placement

/// Pin the dock to the right edge of the main screen's visible frame; re-place
/// whenever the frame changes (resolution, display arrangement, menu/dock bars).
static void ivrit_place_dock(void) {
    NSScreen *screen = [NSScreen screens].firstObject;
    if (screen == nil || s_dockPanel == nil) return;
    NSRect vf = screen.visibleFrame;
    NSRect wanted = NSMakeRect(vf.origin.x + vf.size.width - kDockSize - kDockMargin,
                               vf.origin.y + vf.size.height / 2.0 - kDockSize / 2.0,
                               kDockSize, kDockSize);
    if (!NSEqualRects(wanted, s_dockPanel.frame)) {
        [s_dockPanel setFrame:wanted display:NO];
        ivrit_sync_menu(); // the menu hangs off the dock, reposition with it
    }
}

#pragma mark - UI construction

/// Native dark styling shared by the dock and menu: behind-window HUD material,
/// rounded, on a clear borderless non-activating panel.
static NSVisualEffectView *ivrit_make_dark_effect(NSRect bounds, CGFloat cornerRadius) {
    NSVisualEffectView *effect =
        [[NSVisualEffectView alloc] initWithFrame:CGRectMake(0, 0, bounds.size.width, bounds.size.height)];
    effect.material = NSVisualEffectMaterialHUDWindow;
    effect.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    effect.blendingMode = NSVisualEffectBlendingModeBehindWindow;
    effect.state = NSVisualEffectStateActive;
    effect.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    effect.wantsLayer = YES;
    effect.layer.cornerRadius = cornerRadius;
    effect.layer.masksToBounds = YES;
    return effect;
}

static void ivrit_build_ui(void) {
    if (s_uiReady) return;
    if (s_target == nil) s_target = [[IvritTarget alloc] init];
    IvritTarget *target = s_target;

    // ---- dock: icon-only alef at the right edge ----
    NSRect dockRect = NSMakeRect(0, 0, kDockSize, kDockSize);
    IvritPanel *dock =
        [[IvritPanel alloc] initWithContentRect:dockRect
                                      styleMask:NSWindowStyleMaskBorderless |
                                                NSWindowStyleMaskNonactivatingPanel
                                        backing:NSBackingStoreBuffered
                                          defer:NO];
    dock.backgroundColor = NSColor.clearColor;
    dock.opaque = NO;
    dock.level = NSFloatingWindowLevel + 3;
    dock.hidesOnDeactivate = NO;
    dock.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    dock.hasShadow = NO;
    dock.movable = NO;
    dock.releasedWhenClosed = NO;
    dock.ignoresMouseEvents = NO;
    [dock setCollectionBehavior:NSWindowCollectionBehaviorCanJoinAllSpaces |
                                NSWindowCollectionBehaviorStationary |
                                NSWindowCollectionBehaviorFullScreenAuxiliary |
                                NSWindowCollectionBehaviorIgnoresCycle];

    IvritHoverView *dockView = [[IvritHoverView alloc] initWithFrame:dockRect];
    [dockView addTrackingArea:[[NSTrackingArea alloc] initWithRect:dockView.bounds
        options:NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect
        owner:dockView userInfo:nil]];
    NSVisualEffectView *dockBlur = ivrit_make_dark_effect(dockRect, 9.0);
    [dockView addSubview:dockBlur];

    NSButton *dockButton = [[NSButton alloc] initWithFrame:NSInsetRect(dockView.bounds, 1.0, 1.0)];
    dockButton.title = kDockGlyph;
    dockButton.bordered = NO;
    dockButton.target = target;
    dockButton.action = @selector(dockClicked:);
    dockButton.font = [NSFont systemFontOfSize:20.0 weight:NSFontWeightBold];
    dockButton.contentTintColor = [NSColor colorWithCalibratedWhite:0.95 alpha:1.0];
    dockButton.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [dockView addSubview:dockButton];

    dock.contentView = dockView;
    s_dockPanel = dock;
    [dock orderFrontRegardless];

    // ---- menu: expanded native dark vertical menu ----
    CGFloat menuHeight = kMenuButtonHeight * 8.0 + kMenuPadding * 2.0;
    NSRect menuRect = NSMakeRect(0, 0, kMenuWidth, menuHeight);
    IvritPanel *menu =
        [[IvritPanel alloc] initWithContentRect:menuRect
                                      styleMask:NSWindowStyleMaskBorderless |
                                                NSWindowStyleMaskNonactivatingPanel
                                        backing:NSBackingStoreBuffered
                                          defer:NO];
    menu.backgroundColor = NSColor.clearColor;
    menu.opaque = NO;
    menu.level = NSFloatingWindowLevel + 4;
    menu.hidesOnDeactivate = NO;
    menu.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    menu.hasShadow = YES;
    menu.movable = NO;
    menu.releasedWhenClosed = NO;
    [menu setCollectionBehavior:NSWindowCollectionBehaviorCanJoinAllSpaces |
                                NSWindowCollectionBehaviorStationary |
                                NSWindowCollectionBehaviorFullScreenAuxiliary |
                                NSWindowCollectionBehaviorIgnoresCycle];

    IvritHoverView *menuView = [[IvritHoverView alloc] initWithFrame:menuRect];
    [menuView addTrackingArea:[[NSTrackingArea alloc] initWithRect:menuView.bounds
        options:NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect
        owner:menuView userInfo:nil]];
    NSVisualEffectView *menuBlur = ivrit_make_dark_effect(menuRect, 10.0);
    [menuView addSubview:menuBlur];

    static const struct {
        int tag;
        NSString *label;
    } items[] = {
        {IVRIT_ACTION_READ, @"Read"},
        {IVRIT_ACTION_REVIEW, @"Review"},
        {IVRIT_ACTION_SESSIONS, @"Sessions"},
        {IVRIT_ACTION_PAUSE30, @"Pause 30m"},
        {IVRIT_ACTION_PAUSE60, @"Pause 60m"},
        {IVRIT_ACTION_PAUSE90, @"Pause 90m"},
        {IVRIT_ACTION_RESUME, @"Resume"},
        {IVRIT_ACTION_QUIT, @"Quit"},
    };

    CGFloat y = menuHeight - kMenuPadding - kMenuButtonHeight;
    for (NSUInteger i = 0; i < sizeof(items) / sizeof(items[0]); i++) {
        NSButton *btn =
            [[NSButton alloc] initWithFrame:CGRectMake(kMenuPadding, y,
                                                       kMenuWidth - kMenuPadding * 2.0,
                                                       kMenuButtonHeight)];
        btn.title = items[i].label;
        btn.tag = items[i].tag;
        btn.bordered = NO;
        btn.target = target;
        btn.action = @selector(menuClicked:);
        btn.font = [NSFont menuFontOfSize:13.0];
        btn.contentTintColor = [NSColor colorWithCalibratedWhite:0.95 alpha:1.0];
        btn.autoresizingMask = NSViewWidthSizable | NSViewMinYMargin;
        [menuBlur addSubview:btn];
        y -= kMenuButtonHeight;
    }

    menu.contentView = menuView;
    s_menuPanel = menu;

    s_uiReady = 1;
    ivrit_install_focus_observers();
    ivrit_place_dock();
    if (s_backdropActive) ivrit_rebuild_backdrop_if_needed();
}

#pragma mark - Focus backdrop

static void ivrit_destroy_backdrop(void) {
    for (NSPanel *panel in s_backdropPanels) [panel orderOut:nil];
    s_backdropPanels = nil;
}

/// One dark behind-window blur panel per display; the Rune window is raised
/// exactly one level above these, the dock/menu panels sit higher still.
static void ivrit_build_backdrop(void) {
    NSMutableArray<NSPanel *> *panels = [[NSMutableArray alloc] init];
    for (NSScreen *screen in [NSScreen screens]) {
        NSRect frame = screen.frame;
        IvritBackdropPanel *panel =
            [[IvritBackdropPanel alloc] initWithContentRect:frame
                                                  styleMask:NSWindowStyleMaskBorderless |
                                                            NSWindowStyleMaskNonactivatingPanel
                                                    backing:NSBackingStoreBuffered
                                                      defer:NO];
        panel.backgroundColor = NSColor.clearColor;
        panel.opaque = NO;
        panel.level = NSFloatingWindowLevel;
        panel.hidesOnDeactivate = NO;
        // A visual backdrop must never block access to another application.
        panel.ignoresMouseEvents = YES;
        panel.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
        panel.movable = NO;
        panel.hasShadow = NO;
        panel.releasedWhenClosed = NO;
        [panel setCollectionBehavior:NSWindowCollectionBehaviorCanJoinAllSpaces |
                                     NSWindowCollectionBehaviorStationary |
                                     NSWindowCollectionBehaviorFullScreenAuxiliary |
                                     NSWindowCollectionBehaviorIgnoresCycle];

        NSVisualEffectView *effect = [[NSVisualEffectView alloc]
            initWithFrame:CGRectMake(0, 0, frame.size.width, frame.size.height)];
        effect.material = NSVisualEffectMaterialHUDWindow; // consistent dark blur
        effect.blendingMode = NSVisualEffectBlendingModeBehindWindow;
        effect.state = NSVisualEffectStateActive;
        effect.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        panel.contentView = effect;
        [panels addObject:panel];
    }
    s_backdropPanels = panels;
}

/// Rebuild when the connected display set changed while backdrop is active.
static void ivrit_rebuild_backdrop_if_needed(void) {
    NSUInteger screenCount = [NSScreen screens].count;
    BOOL sameFrames = s_backdropPanels != nil && s_backdropPanels.count == screenCount;
    if (sameFrames) {
        for (NSUInteger i = 0; i < screenCount; i++) {
            if (!NSEqualRects(s_backdropPanels[i].frame, [NSScreen screens][i].frame)) sameFrames = NO;
        }
    }
    if (sameFrames) return;
    ivrit_destroy_backdrop();
    ivrit_build_backdrop();
    for (NSPanel *panel in s_backdropPanels) [panel orderFrontRegardless];
}

#pragma mark - Main window helpers

static NSWindow *ivrit_find_rune_window(void) {
    NSWindow *fallback = nil;
    for (NSWindow *window in [NSApp windows]) {
        if (![window.title isEqualToString:kIvritWindowTitle]) continue;
        if (window.isVisible) return window;
        if (fallback == nil) fallback = window;
    }
    return fallback;
}

static void ivrit_raise_main_window(void) {
    s_runeWindow = ivrit_find_rune_window();
    if (s_runeWindow == nil) return;
    if (s_runeWindow.isMiniaturized) [s_runeWindow deminiaturize:nil];
    if (!s_runeLevelSaved) {
        s_runeSavedLevel = s_runeWindow.level;
        s_runeLevelSaved = 1;
    }
    s_runeWindow.level = NSFloatingWindowLevel + 1; // above backdrop, below menu
    [s_runeWindow makeKeyAndOrderFront:nil];
    [s_runeWindow orderFrontRegardless];
    if (s_mainHidden) s_mainHidden = 0;
    // Activate: raise the app so clicks and keys land in Rune. The flag is
    // deprecated on macOS 14 (no effect) but needed on 10.14…13.
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    [NSApp activateIgnoringOtherApps:YES];
#pragma clang diagnostic pop
}

static void ivrit_lower_main_window(void) {
    if (s_runeWindow != nil && s_runeLevelSaved) {
        s_runeWindow.level = s_runeSavedLevel;
        s_runeLevelSaved = 0;
    }
    s_runeWindow = nil;
}

static void ivrit_restore_previous_app(void) {
    NSRunningApplication *prev = s_prevFrontApp;
    s_prevFrontApp = nil;
    if (prev != nil && ![prev isEqual:[NSRunningApplication currentApplication]]) {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        [prev activateWithOptions:NSApplicationActivateIgnoringOtherApps];
#pragma clang diagnostic pop
    }
}

// Native window lifecycle notifications must release the desktop immediately,
// even while Rune is not rendering a minimized/hidden window. Do not activate
// a previous app here: the user has already chosen where focus should go.
static void ivrit_cancel_hidden_focus(void) {
    if (!s_backdropActive && s_backdropPanels == nil) return;
    s_backdropActive = 0;
    ivrit_destroy_backdrop();
    ivrit_lower_main_window();
    s_prevFrontApp = nil;
    ivrit_push_action(9); // FocusDismissed: synchronize Rust's session state.
}

static void ivrit_install_focus_observers(void) {
    if (s_focusObservers != nil) return;
    s_focusObservers = [NSMutableArray array];
    NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
    for (NSNotificationName name in @[NSWindowWillMiniaturizeNotification,
            NSWindowDidMiniaturizeNotification, NSWindowWillCloseNotification]) {
        id token = [center addObserverForName:name object:nil queue:nil usingBlock:^(NSNotification *note) {
            NSWindow *window = note.object;
            if (window == s_runeWindow || [window.title isEqualToString:kIvritWindowTitle]) {
                ivrit_cancel_hidden_focus();
            }
        }];
        [s_focusObservers addObject:token];
    }
    for (NSNotificationName name in @[NSApplicationWillHideNotification,
            NSApplicationDidResignActiveNotification]) {
        id token = [center addObserverForName:name object:NSApp queue:nil usingBlock:^(NSNotification *note) {
            (void)note;
            ivrit_cancel_hidden_focus();
        }];
        [s_focusObservers addObject:token];
    }
}

#pragma mark - Notifications

/// Async refresh of the cached authorization status; the next notify or
/// notifications_authorized() call observes the result. Never blocks the
/// polling main thread.
static void ivrit_refresh_notif_status(void) {
    if (@available(macOS 10.14, *)) {
        if ([NSBundle mainBundle].bundleIdentifier == nil) {
            s_notifAuthorized = 0;
            return;
        }
        [[UNUserNotificationCenter currentNotificationCenter]
            getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings *settings) {
                UNAuthorizationStatus status = settings.authorizationStatus;
                s_notifAuthorized = (status == UNAuthorizationStatusAuthorized ||
                                     status == UNAuthorizationStatusProvisional)
                                        ? 1
                                        : 0;
            }];
    } else {
        s_notifAuthorized = 0;
    }
}

#pragma mark - C ABI (called from src/platform.rs)

/// Marks intent; real UI creation is deferred to the poll (main thread).
int ivrit_init(void) {
    if (atomic_exchange(&s_initialized, 1)) return 1;
    dispatch_async(dispatch_get_main_queue(), ^{
        if (s_target == nil) s_target = [[IvritTarget alloc] init];
        if ([NSBundle mainBundle].bundleIdentifier != nil) {
            [UNUserNotificationCenter currentNotificationCenter].delegate = s_target;
        }
        ivrit_refresh_notif_status();
        ivrit_build_ui();
    });
    return 1;
}

/// True once the dock/menu bridge is live (main thread has built it).
int ivrit_available(void) {
    return s_uiReady;
}

/// Schedule maintenance outside the host callback, then pop the action queue.
int ivrit_poll_action(void) {
    if (atomic_load(&s_initialized) && !atomic_exchange(&s_maintenancePending, 1)) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (s_uiReady) {
                ivrit_place_dock();
                NSPoint pointer = [NSEvent mouseLocation];
                s_dockInside = NSPointInRect(pointer, s_dockPanel.frame);
                s_menuInside = s_menuPanel.isVisible && NSPointInRect(pointer, s_menuPanel.frame);
                if (s_backdropActive) {
                    NSWindow *window = ivrit_find_rune_window();
                    if (window == nil || !window.isVisible || window.isMiniaturized || NSApp.isHidden) {
                        ivrit_cancel_hidden_focus();
                    } else {
                        ivrit_rebuild_backdrop_if_needed();
                    }
                }
                ivrit_sync_menu();
            }
            atomic_store(&s_maintenancePending, 0);
        });
    }
    return ivrit_pop_action();
}

static void ivrit_focus_now(int on) {
    if (!s_uiReady && on) ivrit_build_ui();
    if ((on != 0) == (s_backdropActive != 0)) return;

    if (on) {
        if (ivrit_find_rune_window() == nil) return;
        NSRunningApplication *front = [NSWorkspace sharedWorkspace].frontmostApplication;
        if (front != nil && ![front isEqual:[NSRunningApplication currentApplication]]) {
            s_prevFrontApp = front;
        }
        s_backdropActive = 1;
        ivrit_rebuild_backdrop_if_needed();
        ivrit_raise_main_window();
    } else {
        s_backdropActive = 0;
        ivrit_destroy_backdrop();
        ivrit_lower_main_window();
        ivrit_restore_previous_app();
    }
}

void ivrit_focus(int on) {
    dispatch_async(dispatch_get_main_queue(), ^{ ivrit_focus_now(on); });
}

static void ivrit_hide_main_now(void) {
    NSWindow *window = ivrit_find_rune_window();
    if (window == nil) {
        s_mainHidden = 1;
        return;
    }
    // Dismiss an active backdrop first: reset the saved level, hide panels and
    // best-effort restore the app that was frontmost before focusing.
    if (s_backdropActive) {
        s_backdropActive = 0;
        ivrit_destroy_backdrop();
        ivrit_lower_main_window();
        ivrit_restore_previous_app();
    }
    [window orderOut:nil];
    s_mainHidden = 1;
    [s_menuPanel orderOut:nil]; // hover can reopen the menu even while main is hidden
    s_pinned = 0;
}

void ivrit_hide_main(void) {
    dispatch_async(dispatch_get_main_queue(), ^{ ivrit_hide_main_now(); });
}

static void ivrit_compact_now(int on) {
    NSWindow *window = ivrit_find_rune_window();
    if (window == nil || (on != 0) == (s_compact != 0)) return;
    if (on) {
        s_fullWindowFrame = window.frame;
        s_fullWindowMinimum = window.contentMinSize;
        window.contentMinSize = NSMakeSize(640, 480);
        [window setContentSize:NSMakeSize(760, 620)];
        [window center];
        s_compact = 1;
    } else {
        window.contentMinSize = s_fullWindowMinimum;
        [window setFrame:s_fullWindowFrame display:YES];
        s_compact = 0;
    }
}

void ivrit_compact(int on) {
    dispatch_async(dispatch_get_main_queue(), ^{ ivrit_compact_now(on); });
}

int ivrit_notifications_authorized(void) {
    return s_notifAuthorized == 1 ? 1 : 0;
}

int ivrit_notification_status(void) {
    os_unfair_lock_lock(&s_notifLock);
    int status = s_notifStatus;
    os_unfair_lock_unlock(&s_notifLock);
    return status;
}

int ivrit_notify(const char *title, const char *body) {
    if (@available(macOS 10.14, *)) {
        // Notification center needs a bundle: a bare released binary must not
        // touch UserNotifications (it would fail or crash); report not-sent.
        if ([NSBundle mainBundle].bundleIdentifier == nil) {
            s_notifAuthorized = 0;
            return -1;
        }
        UNUserNotificationCenter *center = [UNUserNotificationCenter currentNotificationCenter];
        ivrit_refresh_notif_status(); // async; result visible on the next call
        // Warning-first invariant: never claim "sent" without authorization.
        if (s_notifAuthorized != 1) return 0;

        UNMutableNotificationContent *content = [[UNMutableNotificationContent alloc] init];
        content.title = title ? [NSString stringWithUTF8String:title] : @"Ivrit";
        content.body = body ? [NSString stringWithUTF8String:body] : @"";
        content.sound = [UNNotificationSound defaultSound];

        UNTimeIntervalNotificationTrigger *trigger =
            [UNTimeIntervalNotificationTrigger triggerWithTimeInterval:0.1 repeats:NO];
        UNNotificationRequest *request =
            [UNNotificationRequest requestWithIdentifier:[NSUUID UUID].UUIDString
                                                 content:content
                                                 trigger:trigger];
        uint64_t generation = ivrit_begin_notification();
        [center addNotificationRequest:request
                  withCompletionHandler:^(NSError *error) {
                         ivrit_finish_notification(generation, error == nil ? 1 : -1);
                         if (error != nil) {
                             NSLog(@"ivrit_notify addNotificationRequest failed: %@",
                                   error.localizedDescription);
                         }
                     }];
        return 1; // submission initiated; completion reports acceptance/failure
    }
    return -3;
}

/// Only ever called on explicit user action (never automatically at startup).
int ivrit_request_notifications(void) {
    if (@available(macOS 10.14, *)) {
        if ([NSBundle mainBundle].bundleIdentifier == nil) {
            s_notifAuthorized = 0;
            return -1;
        }
        UNUserNotificationCenter *center = [UNUserNotificationCenter currentNotificationCenter];
        UNAuthorizationOptions options =
            UNAuthorizationOptionAlert | UNAuthorizationOptionSound | UNAuthorizationOptionBadge;
        [center requestAuthorizationWithOptions:options
                              completionHandler:^(BOOL granted, NSError *error) {
                                  s_notifAuthorized = granted ? 1 : 0;
                                  if (error != nil) {
                                      NSLog(@"ivrit requestAuthorization failed: %@",
                                            error.localizedDescription);
                                  }
                              }];
        ivrit_refresh_notif_status();
        return 1;
    }
    return -3;
}

static os_unfair_lock s_deckLock = OS_UNFAIR_LOCK_INIT;
static char *s_deckResult = NULL;
static int s_deckPending = 0;

int ivrit_begin_choose_decks(void) {
    os_unfair_lock_lock(&s_deckLock);
    if (s_deckPending || s_deckResult != NULL) {
        os_unfair_lock_unlock(&s_deckLock);
        return 0;
    }
    s_deckPending = 1;
    os_unfair_lock_unlock(&s_deckLock);
    dispatch_async(dispatch_get_main_queue(), ^{
        if (NSApp == nil) [NSApplication sharedApplication];

        NSOpenPanel *panel = [NSOpenPanel openPanel];
        panel.canChooseFiles = YES;
        panel.canChooseDirectories = NO;
        panel.allowsMultipleSelection = YES;
        panel.resolvesAliases = NO;
        panel.title = @"Ivrit — import decks";
        panel.message = @"Choose Anki deck exports (.apkg / .colpkg)";
        panel.prompt = @"Import";
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        panel.allowedFileTypes = @[ @"apkg", @"colpkg" ];
#pragma clang diagnostic pop

        [panel beginWithCompletionHandler:^(NSModalResponse response) {
            NSMutableArray<NSString *> *paths = [NSMutableArray array];
            if (response == NSModalResponseOK) {
                for (NSURL *url in panel.URLs) [paths addObject:url.path ?: @""];
            }
            NSData *data = [NSJSONSerialization dataWithJSONObject:paths options:0 error:NULL];
            NSString *json = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
            char *result = strdup(json.UTF8String ?: "[]");
            os_unfair_lock_lock(&s_deckLock);
            s_deckResult = result;
            s_deckPending = 0;
            os_unfair_lock_unlock(&s_deckLock);
        }];
    });
    return 1;
}

char *ivrit_poll_choose_decks(void) {
    os_unfair_lock_lock(&s_deckLock);
    char *result = s_deckResult;
    s_deckResult = NULL;
    os_unfair_lock_unlock(&s_deckLock);
    return result;
}

void ivrit_free_string(char *pointer) {
    free(pointer);
}
