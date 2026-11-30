#import "UMBackendLocator.h"

@implementation UMBackendStatus
- (instancetype)initWithAvailable:(BOOL)available
                            path:(NSString *)path
                          detail:(NSString *)detail {
    self = [super init];
    if (self) {
        _available = available;
        _path = [path copy];
        _detail = [detail copy];
    }
    return self;
}
@end

@implementation UMBackendLocator

+ (UMBackendStatus *)locateWithBundle:(NSBundle *)bundle
                          environment:(NSDictionary<NSString *, NSString *> *)environment
                          fileManager:(NSFileManager *)fileManager {
    return [self locateWithResourceDirectory:bundle.resourceURL
                                 environment:environment
                                 fileManager:fileManager];
}

+ (UMBackendStatus *)locateWithResourceDirectory:(NSURL *)resourceDirectory
                                     environment:(NSDictionary<NSString *, NSString *> *)environment
                                     fileManager:(NSFileManager *)fileManager {
    NSString *bundled = [resourceDirectory URLByAppendingPathComponent:@"unimount"].path;
    if ([fileManager isExecutableFileAtPath:bundled]) {
        return [[UMBackendStatus alloc] initWithAvailable:YES
                                                    path:bundled
                                                  detail:@"Bundled backend available"];
    }

    NSMutableArray<NSString *> *candidates = [NSMutableArray array];
    NSString *pathVariable = environment[@"PATH"] ?: @"";
    for (NSString *directory in [pathVariable componentsSeparatedByString:@":"]) {
        if (directory.length > 0) {
            [candidates addObject:[directory stringByAppendingPathComponent:@"unimount"]];
        }
    }
    [candidates addObjectsFromArray:@[
        @"/usr/local/bin/unimount",
        @"/opt/homebrew/bin/unimount",
    ]];

    for (NSString *candidate in candidates) {
        if ([fileManager isExecutableFileAtPath:candidate]) {
            return [[UMBackendStatus alloc] initWithAvailable:YES
                                                        path:candidate
                                                      detail:@"Backend found on PATH"];
        }
    }

    return [[UMBackendStatus alloc] initWithAvailable:NO
                                                path:nil
                                              detail:@"Backend not installed"];
}

@end
