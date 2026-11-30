#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN

/// Where the Rust backend was found and whether it can run.
@interface UMBackendStatus : NSObject
@property (nonatomic, readonly) BOOL available;
@property (nonatomic, readonly, copy, nullable) NSString *path;
@property (nonatomic, readonly, copy) NSString *detail;
- (instancetype)initWithAvailable:(BOOL)available
                            path:(nullable NSString *)path
                          detail:(NSString *)detail;
@end

/// Finds the `unimount` CLI bundled with the app, falling back to PATH.
/// Injection points keep it unit-testable without touching the host.
@interface UMBackendLocator : NSObject
+ (UMBackendStatus *)locateWithBundle:(NSBundle *)bundle
                          environment:(NSDictionary<NSString *, NSString *> *)environment
                          fileManager:(NSFileManager *)fileManager;

/// Testable core: searches `resourceDirectory/unimount` and then PATH.
+ (UMBackendStatus *)locateWithResourceDirectory:(nullable NSURL *)resourceDirectory
                                     environment:(NSDictionary<NSString *, NSString *> *)environment
                                     fileManager:(NSFileManager *)fileManager;
@end

NS_ASSUME_NONNULL_END
