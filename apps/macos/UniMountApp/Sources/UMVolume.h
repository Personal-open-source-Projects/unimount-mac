#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN

/// A mounted or unmounted volume discovered on an external device.
/// Pure value object: no DiskArbitration calls, so it is unit-testable.
@interface UMVolume : NSObject

@property (nonatomic, readonly, copy) NSString *bsdName;
@property (nonatomic, readonly, copy) NSString *name;
@property (nonatomic, readonly, copy) NSString *kind;      // raw DA kind, e.g. "msdos"
@property (nonatomic, readonly, copy, nullable) NSString *mountPath;
@property (nonatomic, readonly) unsigned long long size;   // bytes, 0 when unknown
@property (nonatomic, readonly) BOOL mounted;
@property (nonatomic, readonly) BOOL readOnly;
/// Mounted read/write through UniMount's NFS loopback provider (not by macOS).
@property (nonatomic, readonly) BOOL providerMounted;
/// Writable only through UniMount's own driver (NTFS, ext2/3/4), not by macOS.
@property (nonatomic, readonly) BOOL providerReadWrite;

@property (nonatomic, readonly, copy) NSString *displayKind;
@property (nonatomic, readonly, copy) NSString *displaySize;
@property (nonatomic, readonly, copy) NSString *statusText;

- (instancetype)initWithBSDName:(NSString *)bsdName
                           name:(NSString *)name
                           kind:(NSString *)kind
                      mountPath:(nullable NSString *)mountPath
                           size:(unsigned long long)size
                       readOnly:(BOOL)readOnly NS_DESIGNATED_INITIALIZER;
- (instancetype)init NS_UNAVAILABLE;

/// Copy of this volume as mounted by the provider at `path`.
- (UMVolume *)volumeWithProviderMountPath:(NSString *)path readOnly:(BOOL)readOnly;

/// NFS export name the provider uses for a BSD name ("disk4s1" -> "unimount-disk4s1").
/// Must match `unimount serve`.
+ (NSString *)providerExportForBSDName:(NSString *)bsdName;

/// The provider export a mount source names: "127.0.0.1:/unimount-disk4s1/My Drive"
/// (or, from older builds, "127.0.0.1:/unimount-disk4s1") -> "unimount-disk4s1".
/// nil for anything else.
+ (nullable NSString *)providerExportForMountSource:(NSString *)source;

/// Builds a volume from a DiskArbitration description dictionary.
/// Returns nil for internal disks, network volumes, whole disks, and empty entries.
+ (nullable instancetype)volumeWithBSDName:(NSString *)bsdName
                              description:(NSDictionary *)description;

/// YES for partitions typed Linux filesystem (GPT) or Linux (MBR 0x83). macOS has no
/// ext driver, so these carry no volume kind; UniMount lists them as kind "ext".
+ (BOOL)isLinuxDescription:(NSDictionary *)description;

/// YES when the description describes a partition on an external, local device.
+ (BOOL)shouldDisplayDescription:(NSDictionary *)description;

/// Human label for a DiskArbitration volume kind ("msdos" -> "FAT32/16").
+ (NSString *)displayKindForKind:(NSString *)kind;

@end

NS_ASSUME_NONNULL_END
