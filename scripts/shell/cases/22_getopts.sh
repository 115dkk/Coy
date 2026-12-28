# Parse grouped options and restart getopts inside a function.
p() {
  local OPTIND o
  while getopts ":ab:v" o; do
    case $o in
      a) echo a;;
      b) echo "b=$OPTARG";;
      v) echo v;;
      \?) echo "bad $OPTARG";;
      :) echo "need $OPTARG";;
    esac
  done
  shift $((OPTIND-1))
  echo "rest $*"
}
p -a -b val -vx rest1 rest2
p -b
