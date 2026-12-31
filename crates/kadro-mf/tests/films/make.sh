#!/bin/sh
# Makes the films the tests play, with FFmpeg: two seconds with five sounds, one as most
# films are, and some with a single sound that Windows does not know, or not well.
set -eu
cd "$(dirname "$0")"

six='aevalsrc=exprs=0.1*sin(800*PI*t)|0.1*sin(1000*PI*t)|0.1*sin(1200*PI*t)|0|0.1*sin(1400*PI*t)|0.1*sin(1600*PI*t):c=5.1:s=48000:d=2'
two='aevalsrc=exprs=0.1*sin(800*PI*t)|0.1*sin(1000*PI*t):c=stereo:s=8000:d=2'
ffmpeg -v error -y -f lavfi -i testsrc2=s=96x54:r=10:d=2 -f lavfi -i "$six" -f lavfi -i "$two" \
	-map 0 -map 1 -map 1 -map 2 -map 1 -map 2 \
	-c:v libx264 -crf 40 -pix_fmt yuv420p \
	-c:a:0 ac3 -b:a:0 224k -metadata:s:a:0 language=eng -metadata:s:a:0 title='Surround' \
	-c:a:1 flac -ar:a:1 8000 -metadata:s:a:1 language=jpn \
	-c:a:2 pcm_s16be \
	-c:a:3 libvorbis -q:a:3 0 -metadata:s:a:3 language=fre \
	-c:a:4 aac -b:a:4 32k -metadata:s:a:4 language=chi -metadata:s:a:4 title='旁白' \
	-fflags +bitexact -flags:v +bitexact -flags:a +bitexact sounds.mkv

ffmpeg -v error -y -f lavfi -i testsrc2=s=96x54:r=10:d=1 -f lavfi -i "$two" -t 1 \
	-c:v libx264 -crf 40 -pix_fmt yuv420p -c:a aac -b:a 32k \
	-fflags +bitexact -flags:v +bitexact -flags:a +bitexact usual.mp4

single() { # file, sound, FFmpeg's options
	file=$1
	sound=$2
	shift 2
	ffmpeg -v error -y -f lavfi -i testsrc2=s=96x54:r=10:d=2 -f lavfi -i "$sound" \
		-c:v libx264 -crf 40 -pix_fmt yuv420p "$@" \
		-fflags +bitexact -flags:v +bitexact -flags:a +bitexact "$file"
}
single alac.mkv "$(echo "$six" | sed 's/|0|/|0.1*sin(120*PI*t)|/')" -c:a alac -ar 8000
single mp2.mp4 "$two" -c:a mp2 -ar 48000 -b:a 64k
single ipcm.mp4 "$two" -c:a pcm_s24le
