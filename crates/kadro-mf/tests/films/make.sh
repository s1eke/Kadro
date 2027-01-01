#!/bin/sh
# Makes the films the tests play, with FFmpeg: two seconds with five sounds, one as most
# films are, a longer one without a sound, some with a single sound that Windows does not
# know, or not well, and recordings that were cut short.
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

ffmpeg -v error -y -f lavfi -i testsrc2=s=96x54:r=10:d=20 -c:v libx264 -crf 40 -g 50 -pix_fmt yuv420p \
	-fflags +bitexact -flags:v +bitexact long.mp4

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

# Television goes over from stereo to 5.1 and back, here after a second each.
rm -f sound.aac
for sound in "$two" "$six" "$two"; do
	ffmpeg -v error -f lavfi -i "$sound" -t 1 -c:a aac -ar 48000 -b:a 96k -flags +bitexact -f adts - >>sound.aac
done
ffmpeg -v error -y -f lavfi -i testsrc2=s=96x54:r=10:d=3 -i sound.aac -c:v libx264 -crf 40 -g 10 -pix_fmt yuv420p \
	-c:a copy -fflags +bitexact -flags:v +bitexact turns.ts
rm sound.aac

# None of these has an index or says how long it is. That is how a recording is left behind
# when it is cut short.
cut() { # file, FFmpeg's options
	file=$1
	shift
	ffmpeg -v error -y -f lavfi -i testsrc2=s=96x54:r=10:d=6 -f lavfi -i "$two:d=6" \
		"$@" -pix_fmt yuv420p -f matroska -live 1 \
		-fflags +bitexact -flags:v +bitexact -flags:a +bitexact "$file"
}
h264='-c:v libx264 -crf 40 -g 10'
cut cut.mkv -map 0 -map 1 -map 1 $h264 -c:a:0 aac -b:a:0 32k -metadata:s:a:0 language=eng -c:a:1 flac
cut mute.mkv -map 0 -r 25 $h264
SVT_LOG=1 cut pictures.mkv -map 0 -map 0 -map 0 -map 0 -t 2 -s 128x72 -g 10 -crf 40 \
	-c:v:0 libx264 -c:v:1 libx265 -x265-params log-level=none -c:v:2 libsvtav1 -c:v:3 mpeg2video
# Every sound has nothing from 0.8 to 1.4 seconds.
cut gaps.mkv -map 0 -map 1 -map 1 -map 1 -map 1 -map 1 -map 1 -map 1 -map 1 -map 1 -map 1 -t 2 $h264 \
	-c:a:0 aac -c:a:1 libopus -ar:a:1 48000 -c:a:2 libvorbis -c:a:3 libmp3lame -c:a:4 mp2 -ar:a:4 48000 \
	-c:a:5 ac3 -ar:a:5 48000 -c:a:6 flac -c:a:7 alac -c:a:8 pcm_u8 -c:a:9 pcm_s16le \
	-bsf:a 'noise=drop=between(pts*tb\,0.8\,1.4)'
