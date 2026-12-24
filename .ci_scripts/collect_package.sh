#!/bin/bash
# Puts what was built in deploy/, where the workflow takes it from

set -e

mkdir deploy
build_dir="$(pwd)/build"

VERSION=$(cat res/version.txt)
if [[ "$GITHUB_REF" =~ ^refs/pull/ ]]
then
  PR_ID=${GITHUB_REF##refs/pull/}
  PR_ID=${PR_ID%%/merge}
  VERSION=pr-$PR_ID-$VERSION
fi

DEPLOY_FILE=
case "$DEPLOY" in
"linux")
  DEPLOY_FILE=augustus-$VERSION-linux-x86_64.zip
  cp "${build_dir}/augustus.zip" "deploy/$DEPLOY_FILE"
  ;;
"flatpak")
  DEPLOY_FILE=augustus-$VERSION-linux.flatpak
  flatpak build-export export repo
  flatpak build-bundle export augustus.flatpak io.github.dathannobrega.claudius --runtime-repo=https://flathub.org/repo/flathub.flatpakrepo
  cp augustus.flatpak "deploy/$DEPLOY_FILE"
  ;;
"vita")
  DEPLOY_FILE=augustus-$VERSION-vita.vpk
  cp "${build_dir}/augustus.vpk" "deploy/$DEPLOY_FILE"
  ;;
"switch")
  DEPLOY_FILE=augustus-$VERSION-switch.nro
  cp "${build_dir}/augustus.nro" "deploy/$DEPLOY_FILE"
  ;;
"appimage")
  DEPLOY_FILE=augustus-$VERSION-linux.AppImage
  cp "${build_dir}/augustus.AppImage" "deploy/$DEPLOY_FILE"
  ;;
"mac")
  DEPLOY_FILE=augustus-$VERSION-mac.dmg
  cp "${build_dir}/augustus.dmg" "deploy/$DEPLOY_FILE"
  ;;
"android")
  if [ -f "${build_dir}/augustus.apk" ]
  then
    DEPLOY_FILE=augustus-$VERSION-android.apk
    cp "${build_dir}/augustus.apk" "deploy/$DEPLOY_FILE"
  fi
  ;;
"emscripten")
  if [ -f "${build_dir}/augustus.html" ]
  then
    DEPLOY_FILE=augustus-$VERSION-emscripten.html
    cp "${build_dir}/augustus.html" "deploy/$DEPLOY_FILE"
  fi
  ;;
*)
  echo "Unknown deploy type $DEPLOY"
  exit
  ;;
esac
