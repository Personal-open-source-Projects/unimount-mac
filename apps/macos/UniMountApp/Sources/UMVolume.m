#import "UMVolume.h"
#import <DiskArbitration/DiskArbitration.h>
#import <sys/param.h>
#import <sys/mount.h>

@interface UMVolume ()
@property (nonatomic, readwrite) BOOL providerMounted;
@end

@implementation UMVolume

- (instancetype)initWithBSDName:(NSString *)bsdName
                           name:(NSString *)name
                           kind:(NSString *)kind
                      mountPath:(NSString *)mountPath
                           size:(unsigned long long)size
                       readOnly:(BOOL)readOnly {
    self = [super init];
    if (self) {
        _bsdName = [bsdName copy];
        _name = [name copy];
        _kind = [kind copy];
        _mountPath = [mountPath copy];
        _size = size;
        _readOnly = readOnly;
    }
    return self;
}

+ (BOOL)shouldDisplayDescription:(NSDictionary *)description {
    NSNumber *internal = description[(__bridge NSString *)kDADiskDescriptionDeviceInternalKey];
    if (internal.boolValue) {
        return NO;
    }
    NSNumber *network = description[(__bridge NSString *)kDADiskDescriptionVolumeNetworkKey];
    if (network.boolValue) {
        return NO;
    }
    NSNumber *whole = description[(__bridge NSString *)kDADiskDescriptionMediaWholeKey];
    if (whole.boolValue) {
        return NO;
    }
    NSURL *path = description[(__bridge NSString *)kDADiskDescriptionVolumePathKey];
    NSString *name = description[(__bridge NSString *)kDADiskDescriptionVolumeNameKey];
    NSString *kind = description[(__bridge NSString *)kDADiskDescriptionVolumeKindKey];
    return name.length > 0 || kind.length > 0 || path != nil || [self isLinuxDescription:description];
}

+ (BOOL)isLinuxDescription:(NSDictionary *)description {
    NSString *content = description[(__bridge NSString *)kDADiskDescriptionMediaContentKey];
    return [content.uppercaseString isEqualToString:@"0FC63DAF-8483-4772-8E79-3D69D8477DE4"] ||
        [content isEqualToString:@"Linux"];
}

+ (instancetype)volumeWithBSDName:(NSString *)bsdName
                      description:(NSDictionary *)description {
    if (![self shouldDisplayDescription:description]) {
        return nil;
    }

    NSString *name = description[(__bridge NSString *)kDADiskDescriptionVolumeNameKey];
    if (name.length == 0) {
        name = description[(__bridge NSString *)kDADiskDescriptionMediaNameKey];
    }
    if (name.length == 0) {
        name = bsdName;
    }

    NSString *kind = description[(__bridge NSString *)kDADiskDescriptionVolumeKindKey] ?: @"";
    if (kind.length == 0 && [self isLinuxDescription:description]) {
        kind = @"ext";
    }
    NSURL *path = description[(__bridge NSString *)kDADiskDescriptionVolumePathKey];
    NSNumber *size = description[(__bridge NSString *)kDADiskDescriptionMediaSizeKey];

    BOOL readOnly = [kind.lowercaseString isEqualToString:@"ntfs"];
    if (path.path.length > 0) {
        struct statfs st;
        if (statfs(path.path.fileSystemRepresentation, &st) == 0) {
            readOnly = (st.f_flags & MNT_RDONLY) != 0;
        }
    }

    return [[self alloc] initWithBSDName:bsdName
                                   name:name
                                   kind:kind
                              mountPath:path.path
                                   size:size.unsignedLongLongValue
                                readOnly:readOnly];
}

- (UMVolume *)volumeWithProviderMountPath:(NSString *)path readOnly:(BOOL)readOnly {
    UMVolume *copy = [[UMVolume alloc] initWithBSDName:self.bsdName
                                                  name:self.name
                                                  kind:self.kind
                                             mountPath:path
                                                  size:self.size
                                              readOnly:readOnly];
    copy.providerMounted = YES;
    return copy;
}

+ (NSString *)providerExportForBSDName:(NSString *)bsdName {
    return [@"unimount-" stringByAppendingString:bsdName];
}

+ (NSString *)providerExportForMountSource:(NSString *)source {
    NSString *prefix = @"127.0.0.1:/";
    if (![source hasPrefix:prefix]) {
        return nil;
    }
    // The volume name after the export may itself contain anything but '/'.
    NSString *export = [[source substringFromIndex:prefix.length] componentsSeparatedByString:@"/"].firstObject;
    return [export hasPrefix:@"unimount-"] ? export : nil;
}

- (BOOL)providerReadWrite {
    NSString *kind = self.kind.lowercaseString;
    return [kind isEqualToString:@"ntfs"] || [kind isEqualToString:@"ext"];
}

- (BOOL)mounted {
    return self.mountPath.length > 0;
}

- (NSString *)displayKind {
    return [UMVolume displayKindForKind:self.kind];
}

+ (NSString *)displayKindForKind:(NSString *)kind {
    NSString *lower = kind.lowercaseString;
    if ([lower isEqualToString:@"msdos"] || [lower isEqualToString:@"fat"]) {
        return @"FAT32/16";
    }
    if ([lower isEqualToString:@"ntfs"]) {
        return @"NTFS";
    }
    if ([lower isEqualToString:@"ext"]) {
        return @"Linux (ext2/3/4)";
    }
    if ([lower isEqualToString:@"exfat"]) {
        return @"exFAT";
    }
    if ([lower isEqualToString:@"apfs"]) {
        return @"APFS";
    }
    if ([lower isEqualToString:@"hfs"]) {
        return @"HFS+";
    }
    if ([lower isEqualToString:@"ufs"]) {
        return @"UFS";
    }
    if (lower.length == 0) {
        return @"Unknown";
    }
    return lower.uppercaseString;
}

- (NSString *)displaySize {
    if (self.size == 0) {
        return @"—";
    }
    NSByteCountFormatter *formatter = [[NSByteCountFormatter alloc] init];
    formatter.countStyle = NSByteCountFormatterCountStyleFile;
    formatter.allowedUnits = NSByteCountFormatterUseAll;
    return [formatter stringFromByteCount:(long long)self.size];
}

- (NSString *)statusText {
    if (!self.mounted) {
        return @"Not mounted";
    }
    if (self.providerMounted) {
        return self.readOnly ? @"Mounted by UniMount (read-only)" : @"Mounted read/write by UniMount";
    }
    return self.readOnly ? @"Mounted (read-only)" : @"Mounted";
}

@end
