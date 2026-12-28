#!/bin/sh
# Makes the Xcode project, which is not kept in the repository, with TimeBox's icon and the list Apple
# asks for of the system functions it uses. Run on a Mac, from apps/desktop.
set -eu
npm run tauri ios init -- --ci
cd src-tauri/gen/apple
cp ../../icons/ios/*.png Assets.xcassets/AppIcon.appiconset/
cp ../../ios/PrivacyInfo.xcprivacy ./*_iOS/
xcodegen generate
