#import <UIKit/UIKit.h>

extern unsigned clipboard_probe(void);

@interface ClipboardProbeDelegate : UIResponder <UIApplicationDelegate>
@property(nonatomic, strong) UIWindow *window;
@end

@implementation ClipboardProbeDelegate
- (BOOL)application:(UIApplication *)application didFinishLaunchingWithOptions:(NSDictionary *)options {
    self.window = [[UIWindow alloc] initWithFrame:UIScreen.mainScreen.bounds];
    self.window.rootViewController = [[UIViewController alloc] init];
    [self.window makeKeyAndVisible];
    dispatch_async(dispatch_get_main_queue(), ^{
        unsigned result = clipboard_probe();
        NSString *text = [NSString stringWithFormat:@"RESULT: %u\n", result];
        NSString *directory = NSSearchPathForDirectoriesInDomains(NSDocumentDirectory, NSUserDomainMask, YES).firstObject;
        NSError *error = nil;
        if (![text writeToFile:[directory stringByAppendingPathComponent:@"result.txt"]
                    atomically:YES encoding:NSUTF8StringEncoding error:&error]) {
            NSLog(@"result write failed: %@", error);
        }
    });
    return YES;
}
@end

int main(int argc, char **argv) {
    @autoreleasepool {
        return UIApplicationMain(argc, argv, nil, NSStringFromClass(ClipboardProbeDelegate.class));
    }
}
