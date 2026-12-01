#import "UMAppDelegate.h"
#import "UMBackendLocator.h"
#import "UMDiskStore.h"
#import "UMVolume.h"

@interface UMAppDelegate () <NSToolbarDelegate>
@property (nonatomic, strong) NSWindow *window;
@property (nonatomic, strong) NSBox *card;
@property (nonatomic, strong) NSScrollView *scroll;
@property (nonatomic, strong) NSTableView *table;
@property (nonatomic, strong) NSView *emptyState;
@property (nonatomic, strong) NSTextField *subtitleLabel;
@property (nonatomic, strong) NSTextField *statusLabel;
@property (nonatomic, strong) NSTextField *versionLabel;
@property (nonatomic, strong) NSTextField *backendLabel;
@property (nonatomic, strong) NSButton *mountButton;
@property (nonatomic, strong) NSButton *unmountButton;
@property (nonatomic, strong) NSButton *ejectButton;
@property (nonatomic, strong) NSButton *openFinderButton;
@property (nonatomic, strong) UMDiskStore *store;
@property (nonatomic, strong) NSArray<UMVolume *> *volumes;
@property (nonatomic, strong) NSTimer *refreshTimer;
@property (nonatomic, strong) NSStatusItem *statusItem;
@property (nonatomic, strong) NSMenuItem *autoMountItem;
/// NTFS and ext volumes already offered a read/write mount this session (no repeat prompts).
@property (nonatomic, strong) NSMutableSet<NSString *> *autoMountAttempted;
@end

/// Key kept from when only NTFS was offered, so existing users keep their choice.
static NSString *const UMAutoMountNTFSKey = @"AutoMountNTFSReadWrite";
static NSString *const UMAutoMountTitle = @"Auto-mount NTFS & Linux Drives Read/Write";
static NSToolbarItemIdentifier const UMRefreshToolbarItem = @"UMRefreshToolbarItem";
static NSString *const UMMountPlaceholder = @"Mount";

/// SF Symbol at a point size; nil when this macOS has no such symbol.
static NSImage *UMSymbol(NSString *name, CGFloat size) {
    NSImage *image = [NSImage imageWithSystemSymbolName:name accessibilityDescription:nil];
    if (!image) {
        return nil;
    }
    NSImageSymbolConfiguration *configuration =
        [NSImageSymbolConfiguration configurationWithPointSize:size weight:NSFontWeightMedium];
    return [image imageWithSymbolConfiguration:configuration] ?: image;
}

#pragma mark - Badge

/// Small rounded status capsule ("Read/write", "Not mounted").
@interface UMBadgeView : NSBox
@property (nonatomic, copy) NSString *text;
@property (nonatomic, strong) NSColor *tint;
@property (nonatomic, assign, getter=isEmphasized) BOOL emphasized;
- (void)applyStyle;
@end

@interface UMBadgeView ()
@property (nonatomic, strong) NSTextField *label;
@end

@implementation UMBadgeView

- (instancetype)initWithFrame:(NSRect)frame {
    self = [super initWithFrame:frame];
    if (self) {
        self.boxType = NSBoxCustom;
        self.borderWidth = 0;
        self.cornerRadius = 9;
        self.titlePosition = NSNoTitle;
        self.contentViewMargins = NSZeroSize;
        _label = [NSTextField labelWithString:@""];
        _label.font = [NSFont systemFontOfSize:10.5 weight:NSFontWeightSemibold];
        _label.alignment = NSTextAlignmentCenter;
        _label.translatesAutoresizingMaskIntoConstraints = NO;
        [self addSubview:_label];
        [NSLayoutConstraint activateConstraints:@[
            [_label.leadingAnchor constraintEqualToAnchor:self.leadingAnchor constant:8],
            [_label.trailingAnchor constraintEqualToAnchor:self.trailingAnchor constant:-8],
            [_label.centerYAnchor constraintEqualToAnchor:self.centerYAnchor],
        ]];
        [self applyStyle];
    }
    return self;
}

- (void)applyStyle {
    self.label.stringValue = self.text ?: @"";
    NSColor *tint = self.tint ?: [NSColor secondaryLabelColor];
    if (self.isEmphasized) {
        self.fillColor = [[NSColor whiteColor] colorWithAlphaComponent:0.24];
        self.label.textColor = [NSColor whiteColor];
    } else {
        self.fillColor = [tint colorWithAlphaComponent:0.16];
        self.label.textColor = tint;
    }
}

@end

#pragma mark - Card

/// Rounded, bordered container that follows the system light/dark appearance.
@interface UMCardView : NSBox
@end

@implementation UMCardView

- (instancetype)initWithFrame:(NSRect)frame {
    self = [super initWithFrame:frame];
    if (self) {
        self.boxType = NSBoxCustom;
        self.titlePosition = NSNoTitle;
        self.cornerRadius = 10;
        self.borderWidth = 1;
        self.borderColor = [[NSColor separatorColor] colorWithAlphaComponent:0.35];
        self.fillColor = [NSColor controlBackgroundColor];
        self.contentViewMargins = NSZeroSize;
    }
    return self;
}

@end

#pragma mark - Empty state

@interface UMEmptyStateView : NSView
@end

@implementation UMEmptyStateView

- (instancetype)initWithFrame:(NSRect)frame {
    self = [super initWithFrame:frame];
    if (self) {
        NSImageView *icon = [[NSImageView alloc] initWithFrame:NSZeroRect];
        icon.translatesAutoresizingMaskIntoConstraints = NO;
        icon.imageScaling = NSImageScaleProportionallyUpOrDown;
        icon.contentTintColor = [NSColor tertiaryLabelColor];
        NSImageSymbolConfiguration *configuration =
            [NSImageSymbolConfiguration configurationWithPointSize:40 weight:NSFontWeightLight];
        icon.image = [[NSImage imageWithSystemSymbolName:@"externaldrive"
                                 accessibilityDescription:nil]
                      imageWithSymbolConfiguration:configuration];

        NSTextField *title = [NSTextField labelWithString:@"No external drives"];
        title.font = [NSFont systemFontOfSize:15 weight:NSFontWeightSemibold];
        title.textColor = [NSColor secondaryLabelColor];
        title.alignment = NSTextAlignmentCenter;

        NSTextField *hint = [NSTextField wrappingLabelWithString:
            @"Connect a USB, SD card or Thunderbolt drive. NTFS and Linux drives can be "
            @"mounted read/write."];
        hint.font = [NSFont systemFontOfSize:12];
        hint.textColor = [NSColor tertiaryLabelColor];
        hint.alignment = NSTextAlignmentCenter;
        hint.translatesAutoresizingMaskIntoConstraints = NO;

        NSStackView *stack = [NSStackView stackViewWithViews:@[icon, title, hint]];
        stack.orientation = NSUserInterfaceLayoutOrientationVertical;
        stack.alignment = NSLayoutAttributeCenterX;
        stack.spacing = 8;
        stack.translatesAutoresizingMaskIntoConstraints = NO;
        [self addSubview:stack];

        [NSLayoutConstraint activateConstraints:@[
            [icon.widthAnchor constraintEqualToConstant:44],
            [icon.heightAnchor constraintEqualToConstant:44],
            [hint.widthAnchor constraintEqualToConstant:300],
            [stack.centerXAnchor constraintEqualToAnchor:self.centerXAnchor],
            [stack.centerYAnchor constraintEqualToAnchor:self.centerYAnchor],
            [stack.leadingAnchor constraintGreaterThanOrEqualToAnchor:self.leadingAnchor constant:16],
            [stack.trailingAnchor constraintLessThanOrEqualToAnchor:self.trailingAnchor constant:-16],
        ]];
    }
    return self;
}

@end

#pragma mark - Volume row

/// One row: filesystem symbol, volume name, "kind · size · path" and a status badge.
@interface UMVolumeCellView : NSTableCellView
@property (nonatomic, strong) NSTextField *detailField;
@property (nonatomic, strong) UMBadgeView *badge;
@property (nonatomic, strong) NSColor *iconTint;
@end

@implementation UMVolumeCellView

- (instancetype)initWithFrame:(NSRect)frame {
    self = [super initWithFrame:frame];
    if (self) {
        NSImageView *icon = [[NSImageView alloc] initWithFrame:NSZeroRect];
        icon.translatesAutoresizingMaskIntoConstraints = NO;
        icon.imageScaling = NSImageScaleProportionallyUpOrDown;
        [self addSubview:icon];
        self.imageView = icon;

        NSTextField *title = [NSTextField labelWithString:@""];
        title.font = [NSFont systemFontOfSize:13 weight:NSFontWeightSemibold];
        title.lineBreakMode = NSLineBreakByTruncatingTail;
        title.translatesAutoresizingMaskIntoConstraints = NO;
        [self addSubview:title];
        self.textField = title;

        _detailField = [NSTextField labelWithString:@""];
        _detailField.font = [NSFont systemFontOfSize:11];
        _detailField.textColor = [NSColor secondaryLabelColor];
        _detailField.lineBreakMode = NSLineBreakByTruncatingMiddle;
        _detailField.translatesAutoresizingMaskIntoConstraints = NO;
        [self addSubview:_detailField];

        _badge = [[UMBadgeView alloc] initWithFrame:NSZeroRect];
        _badge.translatesAutoresizingMaskIntoConstraints = NO;
        [self addSubview:_badge];

        [NSLayoutConstraint activateConstraints:@[
            [icon.leadingAnchor constraintEqualToAnchor:self.leadingAnchor constant:14],
            [icon.centerYAnchor constraintEqualToAnchor:self.centerYAnchor],
            [icon.widthAnchor constraintEqualToConstant:24],
            [icon.heightAnchor constraintEqualToConstant:24],
            [title.leadingAnchor constraintEqualToAnchor:icon.trailingAnchor constant:12],
            [title.topAnchor constraintEqualToAnchor:self.topAnchor constant:9],
            [title.trailingAnchor constraintLessThanOrEqualToAnchor:_badge.leadingAnchor constant:-10],
            [title.widthAnchor constraintGreaterThanOrEqualToConstant:100],
            [_detailField.leadingAnchor constraintEqualToAnchor:title.leadingAnchor],
            [_detailField.topAnchor constraintEqualToAnchor:title.bottomAnchor constant:1],
            [_detailField.trailingAnchor constraintLessThanOrEqualToAnchor:_badge.leadingAnchor constant:-10],
            [_badge.trailingAnchor constraintEqualToAnchor:self.trailingAnchor constant:-14],
            [_badge.centerYAnchor constraintEqualToAnchor:self.centerYAnchor],
            [_badge.heightAnchor constraintEqualToConstant:20],
        ]];
    }
    return self;
}

/// AppKit flips the row colours to white on a selected row; keep the extra views in step.
- (void)setBackgroundStyle:(NSBackgroundStyle)backgroundStyle {
    [super setBackgroundStyle:backgroundStyle];
    BOOL emphasized = backgroundStyle == NSBackgroundStyleEmphasized;
    self.textField.textColor = emphasized ? [NSColor whiteColor] : [NSColor labelColor];
    self.detailField.textColor = emphasized
        ? [[NSColor whiteColor] colorWithAlphaComponent:0.8]
        : [NSColor secondaryLabelColor];
    self.imageView.contentTintColor = emphasized
        ? [NSColor whiteColor]
        : (self.iconTint ?: [NSColor secondaryLabelColor]);
    self.badge.emphasized = emphasized;
    [self.badge applyStyle];
}

@end

#pragma mark - App delegate

@implementation UMAppDelegate

- (void)applicationDidFinishLaunching:(NSNotification *)notification {
    self.store = [[UMDiskStore alloc] init];
    self.volumes = @[];
    self.autoMountAttempted = [NSMutableSet set];
    [[NSUserDefaults standardUserDefaults] registerDefaults:@{UMAutoMountNTFSKey: @YES}];
    [self buildMenu];
    [self buildStatusItem];
    [self buildWindow];
    [self refresh:nil];
    self.refreshTimer = [NSTimer scheduledTimerWithTimeInterval:2.0
                                                         target:self
                                                       selector:@selector(refresh:)
                                                       userInfo:nil
                                                        repeats:YES];
    [NSApp activateIgnoringOtherApps:YES];
}

/// UniMount keeps running in the menu bar so drives can still be handled and auto-mounted.
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)sender {
    return NO;
}

- (BOOL)applicationShouldHandleReopen:(NSApplication *)sender hasVisibleWindows:(BOOL)visible {
    [self showWindow:nil];
    return YES;
}

- (void)showWindow:(id)sender {
    [NSApp activateIgnoringOtherApps:YES];
    [self.window makeKeyAndOrderFront:nil];
}

- (void)applicationWillTerminate:(NSNotification *)notification {
    [self.refreshTimer invalidate];
}

#pragma mark - Menu

- (void)buildMenu {
    NSMenu *mainMenu = [[NSMenu alloc] init];

    NSMenuItem *appItem = [[NSMenuItem alloc] initWithTitle:@"UniMount"
                                                     action:nil
                                              keyEquivalent:@""];
    NSMenu *appMenu = [[NSMenu alloc] initWithTitle:@"UniMount"];
    [appMenu addItemWithTitle:@"About UniMount"
                       action:@selector(orderFrontStandardAboutPanel:)
                keyEquivalent:@""];
    [appMenu addItem:[NSMenuItem separatorItem]];
    self.autoMountItem = [appMenu addItemWithTitle:UMAutoMountTitle
                                            action:@selector(toggleAutoMount:)
                                     keyEquivalent:@""];
    self.autoMountItem.target = self;
    self.autoMountItem.state = [self autoMountEnabled] ? NSControlStateValueOn : NSControlStateValueOff;
    [appMenu addItem:[NSMenuItem separatorItem]];
    [appMenu addItemWithTitle:@"Quit UniMount"
                       action:@selector(terminate:)
                keyEquivalent:@"q"];
    appItem.submenu = appMenu;
    [mainMenu addItem:appItem];

    NSMenuItem *viewItem = [[NSMenuItem alloc] initWithTitle:@"View"
                                                      action:nil
                                               keyEquivalent:@""];
    NSMenu *viewMenu = [[NSMenu alloc] initWithTitle:@"View"];
    NSMenuItem *refresh = [viewMenu addItemWithTitle:@"Refresh"
                                              action:@selector(refresh:)
                                       keyEquivalent:@"r"];
    refresh.target = self;
    viewItem.submenu = viewMenu;
    [mainMenu addItem:viewItem];

    NSMenuItem *windowItem = [[NSMenuItem alloc] initWithTitle:@"Window"
                                                        action:nil
                                                 keyEquivalent:@""];
    NSMenu *windowMenu = [[NSMenu alloc] initWithTitle:@"Window"];
    [windowMenu addItemWithTitle:@"Minimize"
                          action:@selector(performMiniaturize:)
                   keyEquivalent:@"m"];
    [windowMenu addItemWithTitle:@"Close"
                          action:@selector(performClose:)
                   keyEquivalent:@"w"];
    windowItem.submenu = windowMenu;
    [mainMenu addItem:windowItem];
    NSApp.windowsMenu = windowMenu;

    NSApp.mainMenu = mainMenu;
}

- (BOOL)autoMountEnabled {
    return [[NSUserDefaults standardUserDefaults] boolForKey:UMAutoMountNTFSKey];
}

- (void)buildStatusItem {
    self.statusItem = [[NSStatusBar systemStatusBar] statusItemWithLength:NSVariableStatusItemLength];
    NSImage *icon = [NSImage imageWithSystemSymbolName:@"externaldrive" accessibilityDescription:@"UniMount"];
    icon.template = YES;
    self.statusItem.button.image = icon;
    self.statusItem.button.toolTip = @"UniMount";
    NSMenu *menu = [[NSMenu alloc] init];
    menu.delegate = self;
    self.statusItem.menu = menu;
}

/// Rebuilt each time the menu-bar menu opens, so it always shows the current drives.
- (void)menuNeedsUpdate:(NSMenu *)menu {
    [menu removeAllItems];
    if (self.volumes.count == 0) {
        [menu addItemWithTitle:@"No external drives" action:nil keyEquivalent:@""].enabled = NO;
    }
    for (UMVolume *volume in self.volumes) {
        NSString *title = [NSString stringWithFormat:@"%@ — %@", volume.name, volume.statusText];
        NSMenuItem *item = [menu addItemWithTitle:title action:nil keyEquivalent:@""];
        NSMenu *actions = [[NSMenu alloc] init];
        if ([self canMount:volume]) {
            [self addAction:volume.providerReadWrite ? @"Mount Read/Write" : @"Mount"
                   selector:@selector(mount:) volume:volume menu:actions];
        }
        if (volume.mounted) {
            [self addAction:@"Open in Finder" selector:@selector(openInFinder:) volume:volume menu:actions];
            [self addAction:@"Unmount" selector:@selector(unmount:) volume:volume menu:actions];
        }
        [self addAction:@"Eject" selector:@selector(eject:) volume:volume menu:actions];
        item.submenu = actions;
    }
    [menu addItem:[NSMenuItem separatorItem]];
    [menu addItemWithTitle:@"Open UniMount" action:@selector(showWindow:) keyEquivalent:@""].target = self;
    NSMenuItem *autoMount = [menu addItemWithTitle:UMAutoMountTitle
                                            action:@selector(toggleAutoMount:)
                                     keyEquivalent:@""];
    autoMount.target = self;
    autoMount.state = [self autoMountEnabled] ? NSControlStateValueOn : NSControlStateValueOff;
    [menu addItem:[NSMenuItem separatorItem]];
    [menu addItemWithTitle:@"Quit UniMount" action:@selector(terminate:) keyEquivalent:@""];
}

- (void)addAction:(NSString *)title selector:(SEL)selector volume:(UMVolume *)volume menu:(NSMenu *)menu {
    NSMenuItem *item = [menu addItemWithTitle:title action:selector keyEquivalent:@""];
    item.target = self;
    item.representedObject = volume;
}

/// The menu-bar item's volume, or the window's selection for buttons.
- (UMVolume *)volumeForSender:(id)sender {
    if ([sender isKindOfClass:[NSMenuItem class]] && [sender representedObject]) {
        // Confirmation alerts need the app in front when used from the menu bar.
        [NSApp activateIgnoringOtherApps:YES];
        return [sender representedObject];
    }
    return [self selectedVolume];
}

/// NTFS mounted read-only by macOS can still be remounted read/write.
- (BOOL)canMount:(UMVolume *)volume {
    return !volume.mounted || (volume.providerReadWrite && !volume.providerMounted);
}

#pragma mark - Window

- (NSTextField *)labelWithText:(NSString *)text
                          size:(CGFloat)size
                        weight:(NSFontWeight)weight
                         color:(NSColor *)color {
    NSTextField *label = [NSTextField labelWithString:text];
    label.font = [NSFont systemFontOfSize:size weight:weight];
    label.textColor = color;
    label.translatesAutoresizingMaskIntoConstraints = NO;
    return label;
}

- (void)buildToolbar {
    NSToolbar *toolbar = [[NSToolbar alloc] initWithIdentifier:@"UniMountToolbar"];
    toolbar.delegate = self;
    toolbar.displayMode = NSToolbarDisplayModeIconOnly;
    toolbar.allowsUserCustomization = NO;
    self.window.toolbarStyle = NSWindowToolbarStyleUnified;
    self.window.toolbar = toolbar;
}

- (void)buildWindow {
    NSRect frame = NSMakeRect(0, 0, 760, 560);
    self.window = [[NSWindow alloc] initWithContentRect:frame
                                             styleMask:(NSWindowStyleMaskTitled |
                                                        NSWindowStyleMaskClosable |
                                                        NSWindowStyleMaskMiniaturizable |
                                                        NSWindowStyleMaskResizable)
                                               backing:NSBackingStoreBuffered
                                                 defer:NO];
    self.window.title = @"UniMount";
    self.window.releasedWhenClosed = NO; // reopened from the Dock or menu bar
    self.window.minSize = NSMakeSize(640, 460);
    self.window.tabbingMode = NSWindowTabbingModeDisallowed;
    self.window.titlebarSeparatorStyle = NSTitlebarSeparatorStyleNone;
    [self.window center];
    [self buildToolbar];

    NSView *content = self.window.contentView;
    CGFloat padding = 24;

    NSTextField *title = [self labelWithText:@"External Drives"
                                        size:24
                                      weight:NSFontWeightBold
                                       color:[NSColor labelColor]];
    [content addSubview:title];

    self.subtitleLabel = [self labelWithText:@"Scanning…"
                                        size:12
                                      weight:NSFontWeightRegular
                                       color:[NSColor secondaryLabelColor]];
    [content addSubview:self.subtitleLabel];

    self.backendLabel = [self labelWithText:@"Checking backend…"
                                       size:11
                                     weight:NSFontWeightMedium
                                      color:[NSColor secondaryLabelColor]];
    self.backendLabel.alignment = NSTextAlignmentRight;
    [content addSubview:self.backendLabel];

    self.card = [[UMCardView alloc] initWithFrame:NSZeroRect];
    self.card.translatesAutoresizingMaskIntoConstraints = NO;
    [content addSubview:self.card];

    self.scroll = [[NSScrollView alloc] initWithFrame:NSZeroRect];
    self.scroll.translatesAutoresizingMaskIntoConstraints = NO;
    self.scroll.hasVerticalScroller = YES;
    self.scroll.autohidesScrollers = YES;
    self.scroll.borderType = NSNoBorder;
    self.scroll.drawsBackground = NO;
    [self.card addSubview:self.scroll];

    self.table = [[NSTableView alloc] initWithFrame:NSMakeRect(0, 0, 720, 300)];
    self.table.style = NSTableViewStyleInset;
    self.table.backgroundColor = [NSColor clearColor];
    self.table.rowHeight = 56;
    self.table.intercellSpacing = NSMakeSize(0, 2);
    self.table.headerView = nil;
    self.table.allowsEmptySelection = YES;
    self.table.usesAlternatingRowBackgroundColors = NO;
    self.table.selectionHighlightStyle = NSTableViewSelectionHighlightStyleRegular;
    self.table.columnAutoresizingStyle = NSTableViewUniformColumnAutoresizingStyle;
    self.table.autoresizingMask = NSViewWidthSizable;
    self.table.dataSource = self;
    self.table.delegate = self;
    self.table.target = self;
    self.table.doubleAction = @selector(mountOrOpenSelected:);
    NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:@"volume"];
    column.resizingMask = NSTableColumnAutoresizingMask;
    [self.table addTableColumn:column];
    self.scroll.documentView = self.table;

    self.emptyState = [[UMEmptyStateView alloc] initWithFrame:NSZeroRect];
    self.emptyState.translatesAutoresizingMaskIntoConstraints = NO;
    [self.card addSubview:self.emptyState];

    self.mountButton = [self footerButtonWithTitle:UMMountPlaceholder action:@selector(mount:)];
    self.mountButton.keyEquivalent = @"\r";
    self.unmountButton = [self footerButtonWithTitle:@"Unmount" action:@selector(unmount:)];
    self.ejectButton = [self footerButtonWithTitle:@"Eject" action:@selector(eject:)];
    self.openFinderButton = [self footerButtonWithTitle:@"Open in Finder" action:@selector(openInFinder:)];
    self.openFinderButton.image = UMSymbol(@"folder", 13);
    self.openFinderButton.imagePosition = NSImageLeading;

    self.statusLabel = [self labelWithText:@""
                                      size:11
                                    weight:NSFontWeightRegular
                                     color:[NSColor secondaryLabelColor]];
    self.statusLabel.lineBreakMode = NSLineBreakByTruncatingTail;
    [content addSubview:self.statusLabel];

    self.versionLabel = [self labelWithText:[self versionText]
                                       size:10.5
                                     weight:NSFontWeightRegular
                                      color:[NSColor tertiaryLabelColor]];
    self.versionLabel.alignment = NSTextAlignmentRight;
    self.versionLabel.toolTip = [self versionToolTip];
    [content addSubview:self.versionLabel];

    [NSLayoutConstraint activateConstraints:@[
        [title.topAnchor constraintEqualToAnchor:content.topAnchor constant:20],
        [title.leadingAnchor constraintEqualToAnchor:content.leadingAnchor constant:padding],
        [self.backendLabel.centerYAnchor constraintEqualToAnchor:title.centerYAnchor],
        [self.backendLabel.trailingAnchor constraintEqualToAnchor:content.trailingAnchor constant:-padding],
        [self.backendLabel.leadingAnchor constraintGreaterThanOrEqualToAnchor:title.trailingAnchor constant:12],

        [self.subtitleLabel.topAnchor constraintEqualToAnchor:title.bottomAnchor constant:3],
        [self.subtitleLabel.leadingAnchor constraintEqualToAnchor:title.leadingAnchor],
        [self.subtitleLabel.trailingAnchor constraintLessThanOrEqualToAnchor:content.trailingAnchor
                                                                    constant:-padding],

        [self.card.topAnchor constraintEqualToAnchor:self.subtitleLabel.bottomAnchor constant:18],
        [self.card.leadingAnchor constraintEqualToAnchor:content.leadingAnchor constant:20],
        [self.card.trailingAnchor constraintEqualToAnchor:content.trailingAnchor constant:-20],
        [self.card.bottomAnchor constraintEqualToAnchor:self.mountButton.topAnchor constant:-16],

        [self.scroll.topAnchor constraintEqualToAnchor:self.card.topAnchor],
        [self.scroll.leadingAnchor constraintEqualToAnchor:self.card.leadingAnchor],
        [self.scroll.trailingAnchor constraintEqualToAnchor:self.card.trailingAnchor],
        [self.scroll.bottomAnchor constraintEqualToAnchor:self.card.bottomAnchor],

        [self.emptyState.centerXAnchor constraintEqualToAnchor:self.card.centerXAnchor],
        [self.emptyState.centerYAnchor constraintEqualToAnchor:self.card.centerYAnchor],
        [self.emptyState.leadingAnchor constraintGreaterThanOrEqualToAnchor:self.card.leadingAnchor constant:20],
        [self.emptyState.trailingAnchor constraintLessThanOrEqualToAnchor:self.card.trailingAnchor constant:-20],

        [self.mountButton.leadingAnchor constraintEqualToAnchor:content.leadingAnchor constant:20],
        [self.unmountButton.leadingAnchor constraintEqualToAnchor:self.mountButton.trailingAnchor constant:8],
        [self.unmountButton.centerYAnchor constraintEqualToAnchor:self.mountButton.centerYAnchor],
        [self.ejectButton.leadingAnchor constraintEqualToAnchor:self.unmountButton.trailingAnchor constant:8],
        [self.ejectButton.centerYAnchor constraintEqualToAnchor:self.mountButton.centerYAnchor],
        [self.openFinderButton.trailingAnchor constraintEqualToAnchor:content.trailingAnchor constant:-20],
        [self.openFinderButton.centerYAnchor constraintEqualToAnchor:self.mountButton.centerYAnchor],
        [self.openFinderButton.leadingAnchor constraintGreaterThanOrEqualToAnchor:self.ejectButton.trailingAnchor
                                                                          constant:12],

        [self.statusLabel.topAnchor constraintEqualToAnchor:self.mountButton.bottomAnchor constant:10],
        [self.statusLabel.leadingAnchor constraintEqualToAnchor:content.leadingAnchor constant:padding],
        [self.statusLabel.trailingAnchor constraintLessThanOrEqualToAnchor:self.versionLabel.leadingAnchor
                                                                   constant:-12],
        [self.statusLabel.bottomAnchor constraintEqualToAnchor:content.bottomAnchor constant:-10],

        [self.versionLabel.centerYAnchor constraintEqualToAnchor:self.statusLabel.centerYAnchor],
        [self.versionLabel.trailingAnchor constraintEqualToAnchor:content.trailingAnchor constant:-padding],
    ]];

    [self.window makeKeyAndOrderFront:nil];
    [self updateButtons];
}

- (NSButton *)footerButtonWithTitle:(NSString *)title action:(SEL)action {
    NSButton *button = [NSButton buttonWithTitle:title target:self action:action];
    button.bezelStyle = NSBezelStyleRounded;
    button.controlSize = NSControlSizeRegular;
    button.translatesAutoresizingMaskIntoConstraints = NO;
    [self.window.contentView addSubview:button];
    return button;
}

#pragma mark - Version

- (NSString *)appVersion {
    NSString *shortVersion = NSBundle.mainBundle.infoDictionary[@"CFBundleShortVersionString"];
    return shortVersion.length > 0 ? shortVersion : @"0.3.0";
}

- (NSString *)versionText {
    return [NSString stringWithFormat:@"UniMount %@", [self appVersion]];
}

- (NSString *)versionToolTip {
    NSString *build = NSBundle.mainBundle.infoDictionary[@"CFBundleVersion"] ?: @"—";
    return [NSString stringWithFormat:@"Version %@ (build %@)", [self appVersion], build];
}

#pragma mark - Refresh

- (void)refresh:(id)sender {
    NSString *selected = [self selectedVolume].bsdName;
    self.volumes = [self.store refresh];
    [self.table reloadData];

    if (selected) {
        NSUInteger index = [self.volumes indexOfObjectPassingTest:^BOOL(UMVolume *volume, NSUInteger index, BOOL *stop) {
            (void)index;
            (void)stop;
            return [volume.bsdName isEqualToString:selected];
        }];
        if (index != NSNotFound) {
            [self.table selectRowIndexes:[NSIndexSet indexSetWithIndex:index] byExtendingSelection:NO];
        }
    }

    UMBackendStatus *backend = [self locateBackend];
    self.backendLabel.stringValue = backend.available
        ? [NSString stringWithFormat:@"● Backend ready · %@", backend.path.lastPathComponent]
        : @"● Backend unavailable";
    self.backendLabel.textColor = backend.available ? [NSColor systemGreenColor] : [NSColor systemOrangeColor];
    self.backendLabel.toolTip = backend.path ?: backend.detail;

    NSUInteger mounted = 0;
    for (UMVolume *volume in self.volumes) {
        if (volume.mounted) {
            mounted++;
        }
    }
    if (self.volumes.count == 0) {
        self.subtitleLabel.stringValue = @"Nothing connected right now";
        self.statusLabel.stringValue = @"";
    } else {
        self.subtitleLabel.stringValue = [NSString stringWithFormat:@"%lu external volume%@ · %lu mounted",
                                          (unsigned long)self.volumes.count,
                                          self.volumes.count == 1 ? @"" : @"s",
                                          (unsigned long)mounted];
    }
    self.scroll.hidden = self.volumes.count == 0;
    self.emptyState.hidden = self.volumes.count > 0;
    [self updateButtons];
    [self autoMountNTFS];
}

- (void)toggleAutoMount:(NSMenuItem *)item {
    BOOL enabled = ![self autoMountEnabled];
    [[NSUserDefaults standardUserDefaults] setBool:enabled forKey:UMAutoMountNTFSKey];
    self.autoMountItem.state = enabled ? NSControlStateValueOn : NSControlStateValueOff;
}

/// Offers every newly seen NTFS or ext volume a read/write mount. The administrator prompt is
/// the consent; cancelling it leaves the volume as macOS mounted it.
- (void)autoMountNTFS {
    NSMutableSet *present = [NSMutableSet set];
    UMVolume *candidate = nil;
    for (UMVolume *volume in self.volumes) {
        [present addObject:volume.bsdName];
        if (!candidate && volume.providerReadWrite && !volume.providerMounted &&
            ![self.autoMountAttempted containsObject:volume.bsdName]) {
            candidate = volume;
        }
    }
    // A re-plugged drive is offered again.
    [self.autoMountAttempted intersectSet:present];
    if (!candidate || ![self autoMountEnabled]) {
        return;
    }
    [self.autoMountAttempted addObject:candidate.bsdName];
    [self mountReadWrite:candidate];
}

- (UMBackendStatus *)locateBackend {
    return [UMBackendLocator locateWithBundle:NSBundle.mainBundle
                                  environment:NSProcessInfo.processInfo.environment
                                  fileManager:[NSFileManager defaultManager]];
}

- (NSString *)backendPath {
    UMBackendStatus *backend = [self locateBackend];
    return backend.available ? backend.path : nil;
}

- (void)mountReadWrite:(UMVolume *)volume {
    NSString *backend = [self backendPath];
    if (!backend) {
        [self showError:@"The UniMount backend is missing, so this drive cannot be mounted read/write."
                 volume:volume];
        return;
    }
    if (![UMDiskStore hasFullDiskAccess] && ![self askForFullDiskAccess:volume]) {
        return;
    }
    NSString *error = nil;
    if (![self.store mountVolumeReadWrite:volume backend:backend error:&error]) {
        self.statusLabel.stringValue = [NSString stringWithFormat:@"Read/write mount not started: %@", error];
        return;
    }
    self.statusLabel.stringValue = [NSString stringWithFormat:@"Mounting \"%@\" read/write…", volume.name];
    [self waitForProviderMount:volume.bsdName attempt:0];
}

/// The provider needs a moment to unmount macOS's read-only mount and publish its own.
- (void)waitForProviderMount:(NSString *)bsdName attempt:(NSInteger)attempt {
    [self refresh:nil];
    for (UMVolume *volume in self.volumes) {
        if (![volume.bsdName isEqualToString:bsdName]) {
            continue;
        }
        if (volume.providerMounted) {
            [[NSWorkspace sharedWorkspace] openURL:[NSURL fileURLWithPath:volume.mountPath]];
            return;
        }
        if (attempt >= 30) {
            NSString *log = [self.store providerLogForVolume:volume];
            if ([log containsString:@"Operation not permitted"]) {
                [self askForFullDiskAccess:volume];
                return;
            }
            NSString *reason = log.length > 0 ? log : @"The provider did not report a reason.";
            [self showError:[NSString stringWithFormat:@"UniMount could not mount this volume read/write.\n\n%@", reason]
                     volume:volume];
            return;
        }
    }
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.5 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
        [self waitForProviderMount:bsdName attempt:attempt + 1];
    });
}

/// Explains the one-time Full Disk Access grant. Returns YES to go ahead anyway.
- (BOOL)askForFullDiskAccess:(UMVolume *)volume {
    NSAlert *alert = [[NSAlert alloc] init];
    alert.messageText = [NSString stringWithFormat:@"Allow UniMount to write to \"%@\"", volume.name];
    alert.informativeText =
        @"macOS only lets apps with Full Disk Access write to external drives.\n\n"
        @"1. Click Open Settings.\n"
        @"2. Turn on UniMount (use + to add it from Applications if it is not listed).\n"
        @"3. Choose Quit & Reopen when macOS asks, then mount the drive again.";
    [alert addButtonWithTitle:@"Open Settings"];
    [alert addButtonWithTitle:@"Try Anyway"];
    [alert addButtonWithTitle:@"Cancel"];
    NSModalResponse response = [alert runModal];
    if (response == NSAlertFirstButtonReturn) {
        [UMDiskStore openFullDiskAccessSettings];
        return NO;
    }
    return response == NSAlertSecondButtonReturn;
}

/// Failure report with the safe fallback: macOS's own read-only mount.
- (void)showError:(NSString *)message volume:(UMVolume *)volume {
    NSAlert *alert = [[NSAlert alloc] init];
    alert.messageText = [NSString stringWithFormat:@"\"%@\" is not writable", volume.name];
    alert.informativeText = message;
    // macOS has no ext driver, so there is no read-only fallback for Linux drives.
    BOOL macOSCanRead = ![volume.kind isEqualToString:@"ext"];
    if (macOSCanRead) {
        [alert addButtonWithTitle:@"Mount Read-Only"];
    }
    [alert addButtonWithTitle:macOSCanRead ? @"Cancel" : @"OK"];
    if ([alert runModal] == NSAlertFirstButtonReturn && macOSCanRead) {
        [self.store mountVolume:volume];
        [self performSelector:@selector(finishMount:) withObject:volume.bsdName afterDelay:0.9];
    }
}

#pragma mark - Selection and actions

- (UMVolume *)selectedVolume {
    NSInteger row = self.table.selectedRow;
    if (row < 0 || row >= (NSInteger)self.volumes.count) {
        return nil;
    }
    return self.volumes[row];
}

- (void)updateButtons {
    UMVolume *volume = [self selectedVolume];
    self.mountButton.title = (volume && volume.providerReadWrite) ? @"Mount Read/Write" : UMMountPlaceholder;
    self.mountButton.enabled = volume != nil && [self canMount:volume];
    // The primary action is the window's default button, so it gets the accent fill.
    self.window.defaultButtonCell = self.mountButton.enabled ? self.mountButton.cell : nil;
    self.unmountButton.enabled = volume != nil && volume.mounted;
    self.ejectButton.enabled = volume != nil;
    self.openFinderButton.enabled = volume != nil && volume.mounted;
}

- (void)finishMount:(NSString *)bsdName {
    [self refresh:nil];
    UMVolume *volume = nil;
    for (UMVolume *candidate in self.volumes) {
        if ([candidate.bsdName isEqualToString:bsdName]) {
            volume = candidate;
            break;
        }
    }
    if (volume && volume.mounted && volume.mountPath.length > 0) {
        NSURL *url = [NSURL fileURLWithPath:volume.mountPath];
        [[NSWorkspace sharedWorkspace] openURL:url];
    }
}

/// Double-clicking a row: open it when mounted, otherwise ask to mount it.
- (void)mountOrOpenSelected:(id)sender {
    UMVolume *volume = [self selectedVolume];
    if (!volume) {
        return;
    }
    if (volume.mounted) {
        [self openInFinder:nil];
    } else {
        [self mount:nil];
    }
}

- (void)mount:(id)sender {
    UMVolume *volume = [self volumeForSender:sender];
    if (!volume) {
        return;
    }
    if (volume.providerReadWrite && !volume.providerMounted) {
        // The administrator prompt that follows is the confirmation.
        [self mountReadWrite:volume];
        return;
    }
    if (volume.mounted) {
        return;
    }
    NSAlert *alert = [[NSAlert alloc] init];
    alert.messageText = [NSString stringWithFormat:@"Mount \"%@\"?", volume.name];
    // Always mount with macOS defaults (same as double-clicking in Finder); the
    // system decides read-only vs read-write per filesystem — UniMount does not
    // claim write access it cannot deliver.
    alert.informativeText = @"UniMount asks before changing mount state.";
    [alert addButtonWithTitle:@"Mount"];
    [alert addButtonWithTitle:@"Cancel"];
    if ([alert runModal] != NSAlertFirstButtonReturn) {
        return;
    }
    if ([self.store mountVolume:volume]) {
        [self performSelector:@selector(finishMount:) withObject:volume.bsdName afterDelay:0.9];
    }
}

- (void)unmount:(id)sender {
    UMVolume *volume = [self volumeForSender:sender];
    if (!volume || !volume.mounted) {
        return;
    }
    NSAlert *alert = [[NSAlert alloc] init];
    alert.messageText = [NSString stringWithFormat:@"Unmount \"%@\"?", volume.name];
    alert.informativeText = @"Open files on this volume should be closed first.";
    [alert addButtonWithTitle:@"Unmount"];
    [alert addButtonWithTitle:@"Cancel"];
    if ([alert runModal] != NSAlertFirstButtonReturn) {
        return;
    }
    if ([self.store unmountVolume:volume]) {
        [self performSelector:@selector(refresh:) withObject:nil afterDelay:0.7];
    }
}

- (void)eject:(id)sender {
    UMVolume *volume = [self volumeForSender:sender];
    if (!volume) {
        return;
    }
    NSAlert *alert = [[NSAlert alloc] init];
    alert.messageText = [NSString stringWithFormat:@"Eject \"%@\"?", volume.name];
    alert.informativeText = @"Every volume on this drive will be unmounted, then the drive can be removed.";
    [alert addButtonWithTitle:@"Eject"];
    [alert addButtonWithTitle:@"Cancel"];
    if ([alert runModal] != NSAlertFirstButtonReturn) {
        return;
    }
    self.statusLabel.stringValue = [NSString stringWithFormat:@"Ejecting \"%@\"…", volume.name];
    [self.store ejectVolume:volume completion:^(NSString *error) {
        [self refresh:nil];
        if (!error) {
            self.statusLabel.stringValue = [NSString stringWithFormat:@"\"%@\" can be removed safely.", volume.name];
            return;
        }
        self.statusLabel.stringValue = [NSString stringWithFormat:@"Could not eject \"%@\".", volume.name];
        NSAlert *failed = [[NSAlert alloc] init];
        failed.messageText = [NSString stringWithFormat:@"\"%@\" was not ejected", volume.name];
        failed.informativeText = error;
        [failed runModal];
    }];
}

- (void)openInFinder:(id)sender {
    UMVolume *volume = [self volumeForSender:sender];
    if (volume && volume.mounted && volume.mountPath.length > 0) {
        [[NSWorkspace sharedWorkspace] openURL:[NSURL fileURLWithPath:volume.mountPath]];
    }
}

#pragma mark - Row content

- (NSString *)badgeTextForVolume:(UMVolume *)volume {
    if (!volume.mounted) {
        return @"Not mounted";
    }
    if (volume.providerMounted) {
        return volume.readOnly ? @"UniMount · read-only" : @"UniMount · read/write";
    }
    return volume.readOnly ? @"Read-only" : @"Read/write";
}

- (NSColor *)badgeTintForVolume:(UMVolume *)volume {
    if (!volume.mounted) {
        return [NSColor secondaryLabelColor];
    }
    return volume.readOnly ? [NSColor systemOrangeColor] : [NSColor systemGreenColor];
}

- (NSString *)detailForVolume:(UMVolume *)volume {
    NSMutableArray<NSString *> *parts = [NSMutableArray array];
    if (volume.displayKind.length > 0) {
        [parts addObject:volume.displayKind];
    }
    if (volume.displaySize.length > 0) {
        [parts addObject:volume.displaySize];
    }
    if (volume.mountPath.length > 0) {
        [parts addObject:volume.mountPath];
    }
    return [parts componentsJoinedByString:@" · "];
}

- (NSImage *)symbolForVolume:(UMVolume *)volume {
    NSString *name = volume.mounted ? @"externaldrive.fill" : @"externaldrive";
    return UMSymbol(name, 17);
}

#pragma mark - Table

- (NSInteger)numberOfRowsInTableView:(NSTableView *)tableView {
    return (NSInteger)self.volumes.count;
}

- (NSView *)tableView:(NSTableView *)tableView
   viewForTableColumn:(NSTableColumn *)tableColumn
                  row:(NSInteger)row {
    (void)tableColumn;
    UMVolumeCellView *cell = [tableView makeViewWithIdentifier:@"volume" owner:self];
    if (!cell) {
        cell = [[UMVolumeCellView alloc] initWithFrame:NSMakeRect(0, 0, tableView.bounds.size.width, 56)];
        cell.identifier = @"volume";
    }

    UMVolume *volume = self.volumes[row];
    cell.textField.stringValue = volume.name;
    cell.detailField.stringValue = [self detailForVolume:volume];
    cell.imageView.image = [self symbolForVolume:volume];
    cell.iconTint = volume.mounted ? [NSColor controlAccentColor] : [NSColor tertiaryLabelColor];
    cell.imageView.contentTintColor = cell.iconTint;
    cell.badge.text = [self badgeTextForVolume:volume];
    cell.badge.tint = [self badgeTintForVolume:volume];
    [cell.badge applyStyle];
    cell.textField.toolTip = volume.name;
    cell.detailField.toolTip = volume.mounted ? volume.mountPath : volume.bsdName;
    [cell setBackgroundStyle:cell.backgroundStyle];
    return cell;
}

- (void)tableViewSelectionDidChange:(NSNotification *)notification {
    (void)notification;
    [self updateButtons];
}

#pragma mark - Toolbar

- (NSToolbarItem *)toolbar:(NSToolbar *)toolbar
     itemForItemIdentifier:(NSToolbarItemIdentifier)itemIdentifier
 willBeInsertedIntoToolbar:(BOOL)flag {
    (void)toolbar;
    (void)flag;
    if (![itemIdentifier isEqualToString:UMRefreshToolbarItem]) {
        return nil;
    }
    NSToolbarItem *item = [[NSToolbarItem alloc] initWithItemIdentifier:itemIdentifier];
    item.label = @"Refresh";
    item.paletteLabel = @"Refresh";
    item.toolTip = @"Re-scan external drives";
    item.image = UMSymbol(@"arrow.clockwise", 15);
    item.target = self;
    item.action = @selector(refresh:);
    return item;
}

- (NSArray<NSToolbarItemIdentifier> *)toolbarDefaultItemIdentifiers:(NSToolbar *)toolbar {
    (void)toolbar;
    return @[NSToolbarFlexibleSpaceItemIdentifier, UMRefreshToolbarItem];
}

- (NSArray<NSToolbarItemIdentifier> *)toolbarAllowedItemIdentifiers:(NSToolbar *)toolbar {
    return [self toolbarDefaultItemIdentifiers:toolbar];
}

@end
