#import <Foundation/Foundation.h>
#import "UMVolume.h"

NS_ASSUME_NONNULL_BEGIN

/// Talks to DiskArbitration: enumerates external volumes and performs
/// mount / unmount / eject. All device identifiers come from the OS, never
/// from user text.
@interface UMDiskStore : NSObject

@property (nonatomic, readonly, copy) NSArray<UMVolume *> *volumes;

/// Re-scans /dev and returns volumes sorted by name.
- (NSArray<UMVolume *> *)refresh;

/// Mounts with macOS defaults (same as Finder); the system decides per-filesystem.
- (BOOL)mountVolume:(UMVolume *)volume;
- (BOOL)mountVolume:(UMVolume *)volume readOnly:(BOOL)readOnly;

/// Starts the bundled backend as root (macOS asks for an administrator password) to
/// serve `volume` read/write in Finder. Returns NO with `error` set if it could not be
/// started; the mount itself appears a few seconds later (see `providerLogForVolume:`).
- (BOOL)mountVolumeReadWrite:(UMVolume *)volume
                     backend:(NSString *)backendPath
                       error:(NSString *_Nullable *_Nullable)error;

/// macOS only lets apps with Full Disk Access open external drives for writing, even as
/// root. Probed by reading the user's TCC database, which only such apps can open.
+ (BOOL)hasFullDiskAccess;

/// Opens System Settings at Privacy & Security > Full Disk Access.
+ (void)openFullDiskAccessSettings;

/// The provider's output for `volume`, for failure reports.
- (nullable NSString *)providerLogForVolume:(UMVolume *)volume;
- (BOOL)unmountVolume:(UMVolume *)volume;

/// Ejects the whole drive `volume` is on: releases UniMount's own mounts on it, unmounts
/// every partition, then ejects. `completion` runs on the main thread with nil on
/// success or a reason the user can act on.
- (void)ejectVolume:(UMVolume *)volume completion:(void (^)(NSString *_Nullable error))completion;

@end

NS_ASSUME_NONNULL_END
