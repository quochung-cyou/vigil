-- UNGATED sensitivity run of gate T1, never the gated result: cartographer_ros's
-- published pr2.lua with one change, use_odometry = true, so Cartographer gets the
-- logs' odometry (the bag's /odom, carmen_to_rosbag2.py --with-odom) as the product
-- and slam_toolbox do. The gated runs use pr2.lua unchanged (use_odometry = false).
-- The include-then-override form is cartographer_ros's own
-- (configuration_files/backpack_2d_localization.lua: include "backpack_2d.lua").
include "pr2.lua"

options.use_odometry = true

return options
