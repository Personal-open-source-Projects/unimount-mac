#import "UMDiskStore.h"
#import <DiskArbitration/DiskArbitration.h>
#import <sys/param.h>
#import <sys/mount.h>
#import <unistd.h>
#import <fcntl.h>
#import <AppKit/AppKit.h>

@interface UMDiskStore () {
    DASessionRef _session;
}
@property (nonatomic, readwrite, copy) NSArray<UMVolume *> *volumes;
@end

@implementation UMDiskStore

- (instancetype)init {
    self = [super init];
    if (self) {
        _session = DASessionCreate(kCFAllocatorDefault);
        if (_session) {
            // Needed for DiskArbitration to deliver operation results.
            DASessionScheduleWithRunLoop(_session, CFRunLoopGetMain(), kCFRunLoopCommonModes);
        }
        _volumes = @[];
    }
    return self;
}

- (void)dealloc {
    if (_session) {
        DASessionUnscheduleFromRunLoop(_session, CFRunLoopGetMain(), kCFRunLoopCommonModes);
        CFRelease(_session);
    }
}

static BOOL UMIsPartitionName(NSString *name) {
    static NSRegularExpression *regex;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        regex = [NSRegularExpression regularExpressionWithPattern:@"^disk[0-9]+s[0-9]+$"
                                                          options:0
                                                            error:nil];
    });
    return [regex firstMatchInString:name
                             options:0
                               range:NSMakeRange(0, name.length)] != nil;
}

- (DADiskRef)diskForVolume:(UMVolume *)volume CF_RETURNS_RETAINED {
    if (!_session || volume.bsdName.length == 0) {
        return NULL;
    }
    return DADiskCreateFromBSDName(kCFAllocatorDefault, _session, volume.bsdName.UTF8String);
}

- (NSArray<UMVolume *> *)refresh {
    NSMutableArray<UMVolume *> *found = [NSMutableArray array];
    if (!_session) {
        self.volumes = @[];
        return self.volumes;
    }

    NSArray<NSString *> *entries =
        [[NSFileManager defaultManager] contentsOfDirectoryAtPath:@"/dev" error:nil] ?: @[];
    for (NSString *entry in entries) {
        if (!UMIsPartitionName(entry)) {
            continue;
        }
        DADiskRef disk = DADiskCreateFromBSDName(kCFAllocatorDefault, _session, entry.UTF8String);
        if (!disk) {
            continue;
        }
        NSDictionary *description =
            (__bridge_transfer NSDictionary *)DADiskCopyDescription(disk);
        CFRelease(disk);
        if (!description) {
            continue;
        }
        UMVolume *volume = [UMVolume volumeWithBSDName:entry description:description];
        if (volume) {
            [found addObject:volume];
        }
    }

    NSDictionary<NSString *, UMVolume *> *provider = [self providerMounts];
    for (NSUInteger i = 0; i < found.count; i++) {
        NSString *export = [UMVolume providerExportForBSDName:found[i].bsdName];
        UMVolume *mount = provider[export];
        if (mount) {
            found[i] = [found[i] volumeWithProviderMountPath:mount.mountPath readOnly:mount.readOnly];
        }
    }

    [found sortUsingComparator:^NSComparisonResult(UMVolume *a, UMVolume *b) {
        return [a.name localizedCaseInsensitiveCompare:b.name];
    }];
    self.volumes = found;
    return found;
}

/// Provider mounts keyed by export name ("unimount-disk4s1"); mountPath/readOnly only.
- (NSDictionary<NSString *, UMVolume *> *)providerMounts {
    NSMutableDictionary *mounts = [NSMutableDictionary dictionary];
    struct statfs *list = NULL;
    int count = getmntinfo(&list, MNT_NOWAIT);
    for (int i = 0; i < count; i++) {
        if (strcmp(list[i].f_fstypename, "nfs") != 0) {
            continue;
        }
        NSString *export = [UMVolume providerExportForMountSource:@(list[i].f_mntfromname)];
        if (!export) {
            continue;
        }
        mounts[export] = [[UMVolume alloc] initWithBSDName:export
                                                      name:export
                                                      kind:@"nfs"
                                                 mountPath:@(list[i].f_mntonname)
                                                      size:0
                                                  readOnly:(list[i].f_flags & MNT_RDONLY) != 0];
    }
    return mounts;
}

- (BOOL)mountVolume:(UMVolume *)volume {
    return [self mountVolume:volume readOnly:NO];
}

- (BOOL)mountVolume:(UMVolume *)volume readOnly:(BOOL)readOnly {
    DADiskRef disk = [self diskForVolume:volume];
    if (!disk) {
        return NO;
    }
    CFStringRef rdonly = CFSTR("rdonly");
    CFStringRef arguments[] = {rdonly, NULL};
    DADiskMountWithArguments(disk, NULL, kDADiskMountOptionDefault, NULL, NULL,
                             readOnly ? arguments : NULL);
    CFRelease(disk);
    return YES;
}

static NSString *UMShellQuote(NSString *value) {
    return [NSString stringWithFormat:@"'%@'",
            [value stringByReplacingOccurrencesOfString:@"'" withString:@"'\\''"]];
}

static NSString *UMAppleScriptString(NSString *value) {
    NSString *escaped = [value stringByReplacingOccurrencesOfString:@"\\" withString:@"\\\\"];
    escaped = [escaped stringByReplacingOccurrencesOfString:@"\"" withString:@"\\\""];
    return [NSString stringWithFormat:@"\"%@\"", escaped];
}

+ (BOOL)hasFullDiskAccess {
    NSString *db = [NSHomeDirectory()
        stringByAppendingPathComponent:@"Library/Application Support/com.apple.TCC/TCC.db"];
    int fd = open(db.fileSystemRepresentation, O_RDONLY);
    if (fd < 0) {
        return NO;
    }
    close(fd);
    return YES;
}

+ (void)openFullDiskAccessSettings {
    NSURL *url = [NSURL URLWithString:
        @"x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"];
    [[NSWorkspace sharedWorkspace] openURL:url];
}

- (NSString *)providerLogPathForVolume:(UMVolume *)volume {
    return [NSTemporaryDirectory()
        stringByAppendingPathComponent:[NSString stringWithFormat:@"unimount-%@.log", volume.bsdName]];
}

- (NSString *)providerLogForVolume:(UMVolume *)volume {
    return [NSString stringWithContentsOfFile:[self providerLogPathForVolume:volume]
                                     encoding:NSUTF8StringEncoding
                                        error:nil];
}

- (BOOL)mountVolumeReadWrite:(UMVolume *)volume
                     backend:(NSString *)backendPath
                       error:(NSString **)error {
    // The BSD name came from /dev and matched ^disk[0-9]+s[0-9]+$, but it reaches a root
    // shell, so check again here rather than trust the caller.
    if (!UMIsPartitionName(volume.bsdName) || backendPath.length == 0) {
        if (error) {
            *error = @"Invalid volume or missing backend.";
        }
        return NO;
    }
    NSString *log = [self providerLogPathForVolume:volume];
    [[NSFileManager defaultManager] removeItemAtPath:log error:nil];
    // Backgrounded with output redirected so the script returns at once; the provider
    // keeps serving after UniMount quits and stops when the volume is ejected.
    NSString *command = [NSString stringWithFormat:@"%@ serve %@ --uid %u --gid %u > %@ 2>&1 &",
                         UMShellQuote(backendPath),
                         UMShellQuote([@"/dev/" stringByAppendingString:volume.bsdName]),
                         getuid(), getgid(), UMShellQuote(log)];
    NSString *source = [NSString stringWithFormat:@"do shell script %@ with administrator privileges",
                        UMAppleScriptString(command)];
    NSDictionary *scriptError = nil;
    NSAppleScript *script = [[NSAppleScript alloc] initWithSource:source];
    if (![script executeAndReturnError:&scriptError]) {
        if (error) {
            *error = scriptError[NSAppleScriptErrorMessage] ?: @"Administrator authorization failed.";
        }
        return NO;
    }
    return YES;
}

- (BOOL)unmountVolume:(UMVolume *)volume {
    if (volume.providerMounted) {
        // The provider mounted as this user, so a plain unmount(2) works; the provider
        // notices, flushes the drive and exits.
        return unmount(volume.mountPath.fileSystemRepresentation, 0) == 0;
    }
    DADiskRef disk = [self diskForVolume:volume];
    if (!disk) {
        return NO;
    }
    DADiskUnmount(disk, kDADiskUnmountOptionDefault, NULL, NULL);
    CFRelease(disk);
    return YES;
}

typedef void (^UMEjectCompletion)(NSString *_Nullable error);

static NSString *UMDissenterMessage(DADissenterRef dissenter) {
    DAReturn status = DADissenterGetStatus(dissenter);
    if (status == kDAReturnBusy) {
        return @"The drive is in use. Close any files or apps using it and try again.";
    }
    NSString *text = (__bridge NSString *)DADissenterGetStatusString(dissenter);
    return text.length > 0 ? text : [NSString stringWithFormat:@"macOS refused (error 0x%x).", status];
}

static void UMEjected(DADiskRef disk, DADissenterRef dissenter, void *context) {
    (void)disk;
    UMEjectCompletion completion = (__bridge_transfer UMEjectCompletion)context;
    completion(dissenter ? UMDissenterMessage(dissenter) : nil);
}

static void UMUnmountedForEject(DADiskRef disk, DADissenterRef dissenter, void *context) {
    if (dissenter) {
        UMEjected(disk, dissenter, context);
        return;
    }
    DADiskEject(disk, kDADiskEjectOptionDefault, UMEjected, context);
}

/// Unmounts a provider mount, then waits (polling on the main queue, so the UI stays
/// responsive) for the provider to flush and close the drive, which it signals by
/// removing its mount folder.
- (void)releaseProviderMount:(UMVolume *)volume completion:(UMEjectCompletion)completion {
    if (![self unmountVolume:volume]) {
        completion([NSString stringWithFormat:
                    @"\"%@\" is in use. Close any files or apps using it and try again.", volume.name]);
        return;
    }
    [self waitForProviderRelease:volume attempts:100 completion:completion];
}

- (void)waitForProviderRelease:(UMVolume *)volume
                      attempts:(int)attempts
                    completion:(UMEjectCompletion)completion {
    if (![[NSFileManager defaultManager] fileExistsAtPath:volume.mountPath]) {
        completion(nil);
        return;
    }
    if (attempts <= 0) {
        // Ejecting now could cut off the final write.
        completion([NSString stringWithFormat:
                    @"UniMount is still saving data to \"%@\". Try ejecting again in a moment.", volume.name]);
        return;
    }
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.1 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
        [self waitForProviderRelease:volume attempts:attempts - 1 completion:completion];
    });
}

/// Releases each provider mount in turn, then ejects the whole drive.
- (void)releaseProviderMounts:(NSArray<UMVolume *> *)mounts
                  thenEjectDisk:(DADiskRef)whole
                     completion:(UMEjectCompletion)completion {
    if (mounts.count == 0) {
        DADiskUnmount(whole, kDADiskUnmountOptionWhole, UMUnmountedForEject,
                      (__bridge_retained void *)[completion copy]);
        CFRelease(whole);
        return;
    }
    NSArray<UMVolume *> *rest = [mounts subarrayWithRange:NSMakeRange(1, mounts.count - 1)];
    [self releaseProviderMount:mounts.firstObject completion:^(NSString *error) {
        if (error) {
            CFRelease(whole);
            completion(error);
            return;
        }
        [self releaseProviderMounts:rest thenEjectDisk:whole completion:completion];
    }];
}

- (void)ejectVolume:(UMVolume *)volume completion:(UMEjectCompletion)completion {
    DADiskRef disk = [self diskForVolume:volume];
    DADiskRef whole = disk ? DADiskCopyWholeDisk(disk) : NULL;
    if (disk) {
        CFRelease(disk);
    }
    if (!whole) {
        completion(@"The drive is no longer connected.");
        return;
    }
    // DiskArbitration ejects whole drives only, and does not know UniMount's own mounts,
    // so release those on every partition of this drive first.
    NSString *partitionPrefix = [NSString stringWithFormat:@"%ss", DADiskGetBSDName(whole)];
    NSMutableArray<UMVolume *> *mounts = [NSMutableArray array];
    for (UMVolume *sibling in self.volumes) {
        if (sibling.providerMounted && [sibling.bsdName hasPrefix:partitionPrefix]) {
            [mounts addObject:sibling];
        }
    }
    // Takes ownership of `whole`.
    [self releaseProviderMounts:mounts thenEjectDisk:whole completion:completion];
}

@end
