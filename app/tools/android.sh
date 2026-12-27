#!/bin/sh
# Compiles Kadro's own Java classes (android/java) into android/out/kadro.jar,
# which `nsh package --target android` takes in. Once after a clone, and again
# after a change to them.
set -eu
cd "$(dirname "$0")/.."
sdk=${ANDROID_HOME:-$HOME/Android/Sdk}
platform=$(ls -d "$sdk"/platforms/android-* 2>/dev/null | sort -V | tail -n 1)
if [ -z "$platform" ]; then
  echo "No Android platform in $sdk. Set ANDROID_HOME, or install one with sdkmanager." >&2
  exit 1
fi
rm -rf android/out
mkdir -p android/out/classes
find android/java -name '*.java' -exec \
  javac -Xlint:all,-options --release 11 -classpath "$platform/android.jar" -d android/out/classes {} +
jar --create --file android/out/kadro.jar -C android/out/classes .
rm -r android/out/classes
echo "app/android/out/kadro.jar"
