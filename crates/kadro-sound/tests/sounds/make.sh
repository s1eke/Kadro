#!/bin/sh
# Makes the sounds the tests decode, with FFmpeg. Every speaker has a tone of its
# own, a quarter as loud as can be; `../sounds.rs` knows which.
set -eu
cd "$(dirname "$0")"

tone() { # speaker
	case $1 in
	FL) hz=400 ;; FR) hz=500 ;; FC) hz=600 ;; LFE) hz=60 ;; BL) hz=700 ;;
	BR) hz=800 ;; BC) hz=900 ;; SL) hz=1000 ;; SR) hz=1100 ;; FLC) hz=1200 ;; FRC) hz=1300 ;;
	esac
	printf '0.25*sin(2*PI*%s*t)' $hz
}

make() { # file, seconds, rate, speakers in the order of their bits, FFmpeg's options
	file=$1 long=$2 rate=$3 speakers=$4
	shift 4
	all=
	for speaker in $(echo "${tones:-$speakers}" | tr + ' '); do
		all="$all${all:+|}$(tone "$speaker")"
	done
	ffmpeg -v error -y -f lavfi -i "aevalsrc=exprs=$all:c=$speakers:s=$rate:d=$long" \
		-fflags +bitexact -flags:a +bitexact "$@" "$file"
}

for speakers in FC FC+LFE FL+FR FL+FR+LFE FL+FR+FC FL+FR+FC+LFE FL+FR+BC FL+FR+LFE+BC \
	FL+FR+FC+BC FL+FR+FC+LFE+BC FL+FR+SL+SR FL+FR+FC+SL+SR FL+FR+FC+LFE+SL+SR; do
	make "$speakers.ac3" 0.2 48000 $speakers -c:a ac3 -b:a 192k
done
make 44100.ac3 0.2 44100 FL+FR -c:a ac3 -b:a 128k
make stereo.eac3 0.2 48000 FL+FR -c:a eac3 -b:a 96k
make 5.1.eac3 0.2 48000 FL+FR+FC+LFE+SL+SR -c:a eac3 -b:a 256k

make mono.dts 0.15 48000 FC -c:a dca -strict -2 -b:a 256k
make stereo.dts 0.15 48000 FL+FR -c:a dca -strict -2 -b:a 384k
make quad.dts 0.15 48000 FL+FR+SL+SR -c:a dca -strict -2 -b:a 768k
make 5.1.dts 0.15 48000 FL+FR+FC+LFE+SL+SR -c:a dca -strict -2 -b:a 960k

make stereo.thd 0.1 48000 FL+FR -c:a truehd -strict -2 -sample_fmt s16p
make 5.1.thd 0.1 48000 FL+FR+FC+LFE+SL+SR -c:a truehd -strict -2 -sample_fmt s16p
make 96000.thd 0.05 96000 FL+FR -c:a truehd -strict -2 -sample_fmt s16p

make mono.opus 0.2 48000 FC -c:a libopus -b:a 48k
make stereo.opus 0.2 48000 FL+FR -c:a libopus -b:a 96k
make 5.1.opus 0.2 48000 FL+FR+FC+LFE+BL+BR -c:a libopus -b:a 256k -mapping_family 1
make 7.1.opus 0.2 48000 FL+FR+FC+LFE+BL+BR+SL+SR -c:a libopus -b:a 320k -mapping_family 1

make 7.1.aac 0.2 48000 FL+FR+FC+LFE+BL+BR+SL+SR -c:a aac -b:a 640k -aac_coder fast
# FFmpeg lists these speakers in the first packet: 5.1 has a number only with speakers in
# the back. Of the other eight the list says that the last pair is behind the one before.
make sides.aac 0.2 48000 FL+FR+FC+LFE+SL+SR -c:a aac -b:a 480k -aac_coder fast
# In LATM as well, where every fifth packet has the list.
make sides.latm 0.2 48000 FL+FR+FC+LFE+SL+SR -c:a aac -b:a 480k -aac_coder fast -smc-interval 5
(
	tones=FL+FR+FC+LFE+SL+SR+BL+BR
	make wide.aac 0.2 48000 '7.1(wide)' -c:a aac -b:a 640k -aac_coder fast
)
make 5.1.ogg 0.2 48000 FL+FR+FC+LFE+BL+BR -c:a libvorbis -q:a 4
make 7.1.ogg 0.2 48000 FL+FR+FC+LFE+BL+BR+SL+SR -c:a libvorbis -q:a 4
make 5.1.flac 0.096 48000 FL+FR+FC+LFE+BL+BR -c:a flac -frame_size 512 -sample_fmt s16
make 7.1.flac 0.064 96000 FL+FR+FC+LFE+BL+BR+SL+SR -c:a flac -frame_size 1024 -sample_fmt s32 -bits_per_raw_sample 24

make mono.caf 0.3 48000 FC -c:a alac -sample_fmt s16p
make stereo.caf 0.3 44100 FL+FR -c:a alac -sample_fmt s32p
make 5.1.caf 0.3 48000 FL+FR+FC+LFE+BL+BR -c:a alac -sample_fmt s16p
(
	# The only eight speakers it knows have none at the sides.
	tones=FL+FR+FC+LFE+BL+BR+FLC+FRC
	make wide.caf 0.6 16000 '7.1(wide)' -c:a alac -sample_fmt s16p
)

make stereo.mp2 0.2 48000 FL+FR -c:a mp2 -b:a 192k
# So few bits have tables of their own, and so has half the rate.
make mono.mp2 0.2 32000 FC -c:a mp2 -b:a 48k
make half.mp2 0.2 24000 FL+FR -c:a mp2 -b:a 64k
# Both channels have the higher bands in common, and every frame has a checksum.
make joint.mp2 0.2 44100 FL+FR -c:a libtwolame -mode joint_stereo -error_protection 1 -b:a 96k
