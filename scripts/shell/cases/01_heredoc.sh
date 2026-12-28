# Expand a here document unless quoted, and strip leading tabs with <<-.
name=World
cat <<EOF
Hello $name $((1+2)) $(echo sub)
	tab
EOF
cat <<'EOF'
raw $name `x`
EOF
cat <<-EOF
	stripped
	EOF
