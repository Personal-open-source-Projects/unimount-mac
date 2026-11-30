#import "UMAppDelegate.h"
#import "UMBackendLocator.h"
#import "UMDiskStore.h"
#import "UMVolume.h"

@interface UMAppDelegate ()
@property (nonatomic, strong) NSWindow *window;
@property (nonatomic, strong) NSTableView *table;
@property (nonatomic, strong) NSTextField *statusLabel;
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

- (void)buildMenu {
    NSMenu *mainMenu = [[NSMenu alloc] init];
    NSMenuItem *appItem = [[NSMenuItem alloc] init];
    [mainMenu addItem:appItem];
    NSMenu *appMenu = [[NSMenu alloc] init];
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

- (NSTextField *)labelWithFrame:(NSRect)frame
                           text:(NSString *)text
                           size:(CGFloat)size
                         weight:(NSFontWeight)weight {
    NSTextField *label = [[NSTextField alloc] initWithFrame:frame];
    label.stringValue = text;
    label.bezeled = NO;
    label.editable = NO;
    label.selectable = NO;
    label.drawsBackground = NO;
    label.font = [NSFont systemFontOfSize:size weight:weight];
    return label;
}

- (void)buildWindow {
    NSRect frame = NSMakeRect(0, 0, 780, 480);
    self.window = [[NSWindow alloc] initWithContentRect:frame
                                             styleMask:(NSWindowStyleMaskTitled |
                                                        NSWindowStyleMaskClosable |
                                                        NSWindowStyleMaskMiniaturizable |
                                                        NSWindowStyleMaskResizable)
                                               backing:NSBackingStoreBuffered
                                                 defer:NO];
    self.window.title = @"UniMount";
    self.window.releasedWhenClosed = NO; // reopened from the Dock or menu bar
    self.window.minSize = NSMakeSize(680, 380);
    [self.window center];

    NSView *content = self.window.contentView;
    CGFloat width = NSWidth(content.bounds);

    NSTextField *title = [self labelWithFrame:NSMakeRect(20, 420, 400, 30)
                                         text:@"External Drives"
                                         size:22
                                       weight:NSFontWeightSemibold];
    title.autoresizingMask = NSViewMinYMargin;
    [content addSubview:title];

    NSTextField *subtitle = [self labelWithFrame:NSMakeRect(20, 396, 560, 20)
                                            text:@"Choose a mount mode, then mount. UniMount asks before changing a volume."
                                            size:12
                                          weight:NSFontWeightRegular];
    subtitle.textColor = [NSColor secondaryLabelColor];
    subtitle.autoresizingMask = NSViewMinYMargin;
    [content addSubview:subtitle];

    self.backendLabel = [self labelWithFrame:NSMakeRect(width - 360, 420, 340, 20)
                                        text:@"Backend: checking…"
                                        size:12
                                      weight:NSFontWeightMedium];
    self.backendLabel.alignment = NSTextAlignmentRight;
    self.backendLabel.autoresizingMask = NSViewMinXMargin | NSViewMinYMargin;
    [content addSubview:self.backendLabel];

    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(20, 86, width - 40, 296)];
    scroll.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSBezelBorder;

    self.table = [[NSTableView alloc] initWithFrame:scroll.bounds];
    self.table.dataSource = self;
    self.table.delegate = self;
    self.table.usesAlternatingRowBackgroundColors = YES;
    self.table.rowHeight = 26;
    self.table.allowsEmptySelection = YES;
    self.table.columnAutoresizingStyle = NSTableViewUniformColumnAutoresizingStyle;

    NSArray<NSArray *> *columns = @[
        @[@"name", @"Volume", @260.0],
        @[@"kind", @"Filesystem", @130.0],
        @[@"size", @"Size", @100.0],
        @[@"status", @"Status", @220.0],
    ];
    for (NSArray *spec in columns) {
        NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:spec[0]];
        column.title = spec[1];
        column.width = [spec[2] doubleValue];
        column.minWidth = 80;
        [self.table addTableColumn:column];
    }
    scroll.documentView = self.table;
    [content addSubview:scroll];

    self.mountButton = [self buttonWithTitle:@"Mount" action:@selector(mount:) x:20];
    self.unmountButton = [self buttonWithTitle:@"Unmount" action:@selector(unmount:) x:112];
    self.ejectButton = [self buttonWithTitle:@"Eject" action:@selector(eject:) x:204];
    self.openFinderButton = [self buttonWithTitle:@"Open in Finder" action:@selector(openInFinder:) x:296];
    self.openFinderButton.frame = NSMakeRect(296, 26, 120, 32);

    NSButton *refresh = [self buttonWithTitle:@"Refresh" action:@selector(refresh:) x:0];
    refresh.frame = NSMakeRect(width - 120, 26, 100, 32);
    refresh.autoresizingMask = NSViewMinXMargin;

    self.statusLabel = [self labelWithFrame:NSMakeRect(20, 8, width - 160, 16)
                                       text:@"Scanning…"
                                       size:11
                                     weight:NSFontWeightRegular];
    self.statusLabel.textColor = [NSColor secondaryLabelColor];
    self.statusLabel.autoresizingMask = NSViewWidthSizable | NSViewMaxYMargin;
    [content addSubview:self.statusLabel];

    [self.window makeKeyAndOrderFront:nil];
    [self updateButtons];
}

- (NSButton *)buttonWithTitle:(NSString *)title action:(SEL)action x:(CGFloat)x {
    NSButton *button = [NSButton buttonWithTitle:title target:self action:action];
    button.frame = NSMakeRect(x, 26, 90, 32);
    button.bezelStyle = NSBezelStyleRounded;
    [self.window.contentView addSubview:button];
    return button;
}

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

    UMBackendStatus *backend = [UMBackendLocator locateWithBundle:NSBundle.mainBundle
                                                      environment:NSProcessInfo.processInfo.environment
                                                      fileManager:[NSFileManager defaultManager]];
    self.backendLabel.stringValue = backend.available
        ? [NSString stringWithFormat:@"● Backend ready — %@", backend.path.lastPathComponent]
        : @"○ Backend unavailable";
    self.backendLabel.textColor = backend.available ? [NSColor systemGreenColor] : [NSColor systemOrangeColor];

    NSUInteger mounted = 0;
    for (UMVolume *volume in self.volumes) {
        if (volume.mounted) {
            mounted++;
        }
    }
    self.statusLabel.stringValue = [NSString stringWithFormat:@"%lu external volume%@ · %lu mounted",
                                    (unsigned long)self.volumes.count,
                                    self.volumes.count == 1 ? @"" : @"s",
                                    (unsigned long)mounted];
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

- (NSString *)backendPath {
    UMBackendStatus *backend = [UMBackendLocator locateWithBundle:NSBundle.mainBundle
                                                      environment:NSProcessInfo.processInfo.environment
                                                      fileManager:[NSFileManager defaultManager]];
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

- (UMVolume *)selectedVolume {
    NSInteger row = self.table.selectedRow;
    if (row < 0 || row >= (NSInteger)self.volumes.count) {
        return nil;
    }
    return self.volumes[row];
}

- (void)updateButtons {
    UMVolume *volume = [self selectedVolume];
    self.mountButton.enabled = volume != nil && [self canMount:volume];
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

#pragma mark - Table

- (NSInteger)numberOfRowsInTableView:(NSTableView *)tableView {
    return (NSInteger)self.volumes.count;
}

- (NSView *)tableView:(NSTableView *)tableView
   viewForTableColumn:(NSTableColumn *)tableColumn
                  row:(NSInteger)row {
    NSString *identifier = tableColumn.identifier;
    NSTableCellView *cell = [tableView makeViewWithIdentifier:identifier owner:self];
    if (!cell) {
        cell = [[NSTableCellView alloc] initWithFrame:NSMakeRect(0, 0, tableColumn.width, 26)];
        cell.identifier = identifier;
        NSTextField *field = [[NSTextField alloc] initWithFrame:NSInsetRect(cell.bounds, 6, 3)];
        field.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        field.bezeled = NO;
        field.editable = NO;
        field.selectable = NO;
        field.drawsBackground = NO;
        field.font = [NSFont systemFontOfSize:12];
        field.lineBreakMode = NSLineBreakByTruncatingMiddle;
        [cell addSubview:field];
        cell.textField = field;
    }

    UMVolume *volume = self.volumes[row];
    NSString *text = @"";
    if ([identifier isEqualToString:@"name"]) {
        text = volume.name;
    } else if ([identifier isEqualToString:@"kind"]) {
        text = volume.displayKind;
    } else if ([identifier isEqualToString:@"size"]) {
        text = volume.displaySize;
    } else {
        text = volume.mounted ? [NSString stringWithFormat:@"%@ at %@", volume.statusText, volume.mountPath]
                              : volume.statusText;
    }
    cell.textField.stringValue = text;
    cell.textField.toolTip = volume.mounted ? volume.mountPath : volume.bsdName;
    return cell;
}

- (void)tableViewSelectionDidChange:(NSNotification *)notification {
    [self updateButtons];
}

@end
