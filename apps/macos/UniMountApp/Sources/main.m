#import <Cocoa/Cocoa.h>
#import "UMAppDelegate.h"
#import "UMDiskStore.h"
#import "UMVolume.h"

static UMDiskStore *UMStoreWithVolumes(void) {
    UMDiskStore *store = [[UMDiskStore alloc] init];
    [store refresh];
    return store;
}

static UMVolume *UMFindVolume(UMDiskStore *store, NSString *bsdName) {
    for (UMVolume *volume in store.volumes) {
        if ([volume.bsdName isEqualToString:bsdName]) {
            return volume;
        }
    }
    return nil;
}

static int UMPrintVolumes(void) {
    UMDiskStore *store = [[UMDiskStore alloc] init];
    NSArray<UMVolume *> *volumes = [store refresh];
    NSMutableArray *rows = [NSMutableArray arrayWithCapacity:volumes.count];
    for (UMVolume *volume in volumes) {
        [rows addObject:@{
            @"bsdName": volume.bsdName,
            @"name": volume.name,
            @"kind": volume.kind,
            @"displayKind": volume.displayKind,
            @"mounted": @(volume.mounted),
            @"readOnly": @(volume.readOnly),
            @"mountPath": volume.mountPath ?: [NSNull null],
            @"size": @(volume.size),
        }];
    }
    NSData *json = [NSJSONSerialization dataWithJSONObject:rows
                                                   options:NSJSONWritingPrettyPrinted
                                                     error:nil];
    if (!json) {
        return 1;
    }
    fwrite(json.bytes, 1, json.length, stdout);
    fputc('\n', stdout);
    return 0;
}


int main(int argc, const char *argv[]) {
    @autoreleasepool {
        for (int i = 1; i < argc; i++) {
            if (strcmp(argv[i], "--list") == 0) {
                return UMPrintVolumes();
            }
            if (strcmp(argv[i], "--version") == 0) {
                printf("UniMount 0.3.0\n");
                return 0;
            }
            BOOL isAction = strcmp(argv[i], "--mount") == 0 ||
                            strcmp(argv[i], "--unmount") == 0 ||
                            strcmp(argv[i], "--eject") == 0;
            if (isAction) {
                if (i + 1 >= argc) {
                    fprintf(stderr, "missing BSD name\n");
                    return 2;
                }
                NSString *bsdName = @(argv[i + 1]);
                UMDiskStore *store = UMStoreWithVolumes();
                UMVolume *volume = UMFindVolume(store, bsdName);
                if (!volume) {
                    fprintf(stderr, "volume %s not found\n", argv[i + 1]);
                    return 3;
                }
                BOOL ok = NO;
                BOOL readOnly = NO;
                for (int j = 1; j < argc; j++) {
                    readOnly = readOnly || strcmp(argv[j], "--read-only") == 0;
                }
                if (strcmp(argv[i], "--mount") == 0) {
                    ok = [store mountVolume:volume readOnly:readOnly];
                } else if (strcmp(argv[i], "--unmount") == 0) {
                    ok = [store unmountVolume:volume];
                } else {
                    __block BOOL done = NO;
                    __block NSString *ejectError = nil;
                    [store ejectVolume:volume completion:^(NSString *error) {
                        ejectError = error;
                        done = YES;
                    }];
                    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:30];
                    while (!done && deadline.timeIntervalSinceNow > 0) {
                        [[NSRunLoop currentRunLoop] runMode:NSDefaultRunLoopMode
                                                 beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.1]];
                    }
                    ok = done && ejectError == nil;
                    if (ejectError) {
                        fprintf(stderr, "%s\n", ejectError.UTF8String);
                    }
                }
                [NSThread sleepForTimeInterval:1.5];
                printf("%s %s\n", ok ? "ok" : "failed", argv[i + 1]);
                return ok ? 0 : 4;
            }
        }

        NSApplication *application = [NSApplication sharedApplication];
        [application setActivationPolicy:NSApplicationActivationPolicyRegular];
        UMAppDelegate *delegate = [[UMAppDelegate alloc] init];
        application.delegate = delegate;
        [application run];
    }
    return 0;
}
