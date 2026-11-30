#import <Foundation/Foundation.h>
#import <DiskArbitration/DiskArbitration.h>
#import "UMVolume.h"
#import "UMBackendLocator.h"

static int failures = 0;
static int checks = 0;

#define CHECK(condition, message) do { \
    checks++; \
    if (!(condition)) { \
        failures++; \
        fprintf(stderr, "FAIL: %s\n", [(message) UTF8String]); \
    } \
} while (0)

static NSDictionary *Description(BOOL internal, BOOL network, BOOL whole,
                                 NSString *name, NSString *kind, NSString *path) {
    NSMutableDictionary *description = [NSMutableDictionary dictionary];
    description[(__bridge NSString *)kDADiskDescriptionDeviceInternalKey] = @(internal);
    description[(__bridge NSString *)kDADiskDescriptionVolumeNetworkKey] = @(network);
    description[(__bridge NSString *)kDADiskDescriptionMediaWholeKey] = @(whole);
    description[(__bridge NSString *)kDADiskDescriptionMediaSizeKey] = @(64000000);
    if (name) {
        description[(__bridge NSString *)kDADiskDescriptionVolumeNameKey] = name;
    }
    if (kind) {
        description[(__bridge NSString *)kDADiskDescriptionVolumeKindKey] = kind;
    }
    if (path) {
        description[(__bridge NSString *)kDADiskDescriptionVolumePathKey] =
            [NSURL fileURLWithPath:path];
    }
    return description;
}

static void TestVolumeParsing(void) {
    UMVolume *volume = [UMVolume volumeWithBSDName:@"disk4s1"
                                       description:Description(NO, NO, NO, @"BACKUP", @"msdos", @"/Volumes/BACKUP")];
    CHECK(volume != nil, @"external FAT volume is parsed");
    CHECK([volume.name isEqualToString:@"BACKUP"], @"volume name is kept");
    CHECK([volume.displayKind isEqualToString:@"FAT32/16"], @"msdos maps to FAT32/16");
    CHECK(volume.mounted, @"volume with a mount path is mounted");
    CHECK([volume.statusText isEqualToString:@"Mounted"], @"status reflects mount state");
    CHECK(volume.size == 64000000, @"size is copied from the description");

    UMVolume *ntfs = [UMVolume volumeWithBSDName:@"disk5s1"
                                     description:Description(NO, NO, NO, @"WIN", @"ntfs", nil)];
    CHECK([ntfs.displayKind isEqualToString:@"NTFS"], @"ntfs is labelled NTFS");
    CHECK(!ntfs.mounted, @"volume without a path is unmounted");

    UMVolume *unknown = [UMVolume volumeWithBSDName:@"disk6s1"
                                        description:Description(NO, NO, NO, @"X", @"ext4", nil)];
    CHECK([unknown.displayKind isEqualToString:@"EXT4"], @"unknown kinds are upper-cased");
}

static void TestFiltering(void) {
    CHECK(![UMVolume shouldDisplayDescription:Description(YES, NO, NO, @"Macintosh HD", @"apfs", @"/")],
          @"internal disks are hidden");
    CHECK(![UMVolume shouldDisplayDescription:Description(NO, YES, NO, @"share", @"smbfs", nil)],
          @"network volumes are hidden");
    CHECK(![UMVolume shouldDisplayDescription:Description(NO, NO, YES, @"USB", @"msdos", nil)],
          @"whole disks are hidden");
    CHECK([UMVolume shouldDisplayDescription:Description(NO, NO, NO, @"USB", @"msdos", nil)],
          @"external partitions are shown");
    CHECK([UMVolume volumeWithBSDName:@"disk9" description:Description(YES, NO, NO, @"Mac", @"apfs", nil)] == nil,
          @"hidden descriptions produce no volume");

    NSMutableDictionary *empty = [Description(NO, NO, NO, nil, nil, nil) mutableCopy];
    CHECK([UMVolume volumeWithBSDName:@"disk7s1" description:empty] == nil,
          @"descriptions with no volume information are ignored");
}

static void TestLinuxPartitions(void) {
    NSString *contentKey = (__bridge NSString *)kDADiskDescriptionMediaContentKey;
    NSMutableDictionary *gpt = [Description(NO, NO, NO, nil, nil, nil) mutableCopy];
    gpt[contentKey] = @"0FC63DAF-8483-4772-8E79-3D69D8477DE4";
    UMVolume *ext = [UMVolume volumeWithBSDName:@"disk8s1" description:gpt];
    CHECK(ext != nil, @"GPT Linux filesystem partitions are listed");
    CHECK([ext.kind isEqualToString:@"ext"], @"Linux partitions get kind ext");
    CHECK([ext.displayKind isEqualToString:@"Linux (ext2/3/4)"], @"ext is labelled Linux");
    CHECK(ext.providerReadWrite, @"ext is mounted read/write by UniMount");
    CHECK(!ext.mounted, @"unrecognised by macOS, so not mounted");

    NSMutableDictionary *mbr = [Description(NO, NO, NO, nil, nil, nil) mutableCopy];
    mbr[contentKey] = @"Linux";
    CHECK([UMVolume volumeWithBSDName:@"disk8s2" description:mbr].providerReadWrite,
          @"MBR Linux (0x83) partitions are listed as ext");

    NSMutableDictionary *swap = [Description(NO, NO, NO, nil, nil, nil) mutableCopy];
    swap[contentKey] = @"0657FD6D-A4AB-43C4-84E5-0933C84B4F4F";
    CHECK([UMVolume volumeWithBSDName:@"disk8s3" description:swap] == nil, @"Linux swap is ignored");

    UMVolume *ntfs = [UMVolume volumeWithBSDName:@"disk5s1"
                                     description:Description(NO, NO, NO, @"WIN", @"ntfs", nil)];
    UMVolume *fat = [UMVolume volumeWithBSDName:@"disk4s1"
                                    description:Description(NO, NO, NO, @"USB", @"msdos", nil)];
    CHECK(ntfs.providerReadWrite && !fat.providerReadWrite, @"only NTFS and ext need UniMount's driver");
}

static void TestProviderMountSources(void) {
    CHECK([[UMVolume providerExportForMountSource:@"127.0.0.1:/unimount-disk4s1/My Drive"]
              isEqualToString:@"unimount-disk4s1"], @"named mount source maps to its export");
    CHECK([[UMVolume providerExportForMountSource:@"127.0.0.1:/unimount-disk4s1"]
              isEqualToString:@"unimount-disk4s1"], @"older unnamed mount source still maps");
    CHECK([UMVolume providerExportForMountSource:@"127.0.0.1:/other/x"] == nil, @"foreign exports are ignored");
    CHECK([UMVolume providerExportForMountSource:@"server:/unimount-disk4s1"] == nil,
          @"only loopback mounts are UniMount's");
    CHECK([[UMVolume providerExportForMountSource:[UMVolume providerExportForBSDName:@"disk9s2"]] ?: @"x"
              isEqualToString:@"x"], @"a bare export without host is not a mount source");
}

static void TestBackendLocator(void) {
    NSFileManager *fm = [NSFileManager defaultManager];
    NSString *temporary = [NSTemporaryDirectory() stringByAppendingPathComponent:
                           [NSString stringWithFormat:@"unimount-test-%@", NSUUID.UUID.UUIDString]];
    [fm createDirectoryAtPath:temporary withIntermediateDirectories:YES attributes:nil error:nil];
    NSString *binary = [temporary stringByAppendingPathComponent:@"unimount"];
    [@"#!/bin/sh\nexit 0\n" writeToFile:binary atomically:YES encoding:NSUTF8StringEncoding error:nil];
    [fm setAttributes:@{NSFilePosixPermissions: @(0700)} ofItemAtPath:binary error:nil];

    NSDictionary *environment = @{@"PATH": temporary};
    UMBackendStatus *status = [UMBackendLocator locateWithResourceDirectory:nil
                                                                 environment:environment
                                                                 fileManager:fm];
    CHECK(status.available, @"backend on PATH is found");
    CHECK([status.path isEqualToString:binary], @"locator returns the PATH candidate");

    UMBackendStatus *missing = [UMBackendLocator locateWithResourceDirectory:[NSURL fileURLWithPath:@"/nonexistent"]
                                                                 environment:@{@"PATH": @"/nonexistent"}
                                                                 fileManager:fm];
    CHECK(!missing.available, @"missing backend is reported unavailable");
    CHECK(missing.path == nil, @"missing backend has no path");

    [fm removeItemAtPath:temporary error:nil];
}

int main(void) {
    @autoreleasepool {
        TestVolumeParsing();
        TestFiltering();
        TestLinuxPartitions();
        TestProviderMountSources();
        TestBackendLocator();
    }
    if (failures == 0) {
        printf("ok %d checks\n", checks);
        return 0;
    }
    fprintf(stderr, "%d of %d checks failed\n", failures, checks);
    return 1;
}
