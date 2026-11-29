# Ánh xạ CircuitGraph 1.0–1.2 sang dữ liệu thiết kế gốc

Đối chiếu dùng checkout Contracts tại revision
`65c6c0c173be3f30c198d0cbb0521dc9bd98ef58`. Các schema và validator liên quan
có cùng nội dung với revision tham chiếu
`1d092e2ab061537d8bdec3ec020ff03e779fe11f`. Baseline ngày 16/10 lưu các mốc
tương thích của schema, ảnh bộ nhớ và giao diện công khai. Các bảng đường dẫn
trường chi tiết trong [bản tiếng Anh](../../en/architecture/circuitgraph-mapping.md)
là căn cứ cho adapter sau này. Contracts sở hữu các phiên bản CircuitGraph,
kể cả hợp đồng trao đổi dẫn xuất trong tương lai.

## Định danh, đồ thị và dữ liệu điện

Phân luồng bằng đúng `schema_version` nguồn. Giữ byte CircuitGraph gốc và
phân biệt `circuit_id` với ID dự án, ID tài liệu trong sổ đăng ký và ID của
dịch vụ. ID module và tiếp điểm cần bảng ánh xạ không va chạm khi chứa Unicode,
dấu dành riêng hoặc dài hơn giới hạn đích. Một type đã biết trỏ đến đúng
component, revision và variant trong thư viện. Giữ type chưa phân giải làm dữ
liệu nguồn. Khi chuyển `source` và `destination` thành net, giữ hướng và
metadata riêng của cạnh nếu cần tái tạo nguồn. Không suy ra driver, liên kết,
hoặc quyền thực thi từ vị trí và giao cắt.

Thư viện sở hữu định nghĩa chân, chiều, độ rộng, miền tín hiệu và khóa revision
của package, footprint, mô hình. Lưu giá trị điện theo đơn vị rõ ràng và giữ
số thập phân chính xác. Chỉ đổi phần trăm dung sai sang ppm nếu biểu diễn được
đúng. Giữ quy tắc ưu tiên trường chuẩn trước bí danh cũ. Giá trị công tắc và
thiết bị đầu vào là cấu hình điều khiển đã lưu của thể hiện. Các giá trị đó
khác với tác động lúc chạy. Ảnh bộ nhớ cũ có từ 1 đến 256 ô 8 bit, số byte bằng
độ sâu. Có thể chuyển không mất dữ liệu sang từ hexa hoặc tài sản được khóa.
Độ rộng và thời gian thực thi phần cứng vẫn thuộc bên sở hữu tương ứng.

## Breadboard, cơ khí và trình bày

Định nghĩa breadboard gốc ghi tiếp điểm, tọa độ cục bộ và node nội tại. Cấu
hình lắp ráp ghi thể hiện board, package chính xác, tiếp điểm đã gán và chế độ
gắn cứng hoặc mềm. Chân trùng tiếp điểm hoặc tiếp điểm nằm ngoài board được
chọn là dữ liệu sai. Mô tả linh kiện tháo rời vẫn giữ khóa part và package.
Profile cơ khí và revision hình học thuộc thư viện. Điểm điều khiển gắn
mềm và tuyến jumper thuộc thể hiện. Giữ hình học riêng của package và thông
số khoang trong tài sản nguồn nếu chưa có tương đương trực tiếp.

Đơn vị thế giới của board chuẩn cũ là 0,13 trên 2,54 mm. Adapter phải chọn
khung, gốc và hệ trục đúng của nguồn. Rigid yaw dùng độ quanh Y. Pose mềm dùng
Euler YXZ cố định. Đổi cơ sở quay bằng (B R B^{-1}), đổi cơ sở và scale
tịnh tiến tương ứng, rồi kiểm tra mất chính xác. Không mặc định tọa độ
Three.js và tọa độ assembly trùng nhau. Khi thiếu tọa độ hoặc tham chiếu,
giữ thông tin vắng mặt hoặc dùng đúng quy tắc mặc định của nguồn.

Schema lưu màu, lớp, khung điểm, kiểu tuyến, chữ, cỡ chữ và đệm theo định dạng
có kiểu khi tương đương. Giữ các trường mở rộng chưa rõ. Chỉ chuyển độ dày
hiển thị sang đường kính vật lý nếu có quy tắc rõ ràng. Nhãn trình bày không
phải đầu nối điện.

Mount lịch sử yêu cầu mỗi chân package có đúng một điểm gắn. Thiết kế native
dở dang phải hoàn thiện trước khi chiếu ngược theo quy tắc nghiêm ngặt. Điểm
hiển thị trong khung module yêu cầu `moduleId`. Độ dày phải dương, chiều cao
và lớp không âm, còn màu dùng token RGB sáu chữ số.

## Ranh giới tích hợp

Dùng `EngineeringDocument::decode`, `netlist`, `contact_nodes`,
`world_transforms` và `EngineeringIndex` để lấy dữ liệu tác giả và kiểm tra
đúng revision. Adapter cần chốt quy tắc cho bus và phân cấp, hướng của net thụ
động, độ chính xác, đồ thị gắn chưa hoàn chỉnh, dữ liệu thời gian và đánh giá
qua bộ giải riêng. Dữ liệu công bố API, phân trang, quyền sở hữu dịch vụ, thông
tin trạm, snapshot thí nghiệm, thu mẫu và phân quyền thực thi giữ ở bên sở hữu.
API phiên bản 2.0 phân biệt summary, document, danh sách, tạo và lưu.
`base_revision` là revision của dịch vụ. Chỉ `SAVED_DOCUMENT` dùng cặp
`document_id,revision`. `ASSIGNMENT_CONTEXT` dùng
`graph_schema_version` null. Cặp `circuit_document_id,circuit_revision`
loại trừ đồ thị inline `circuit_graph`. `SimulationRequestV2.inputs` là
tác động lúc chạy.

<!-- source: docs/en/architecture/circuitgraph-mapping.md -->
<!-- source-sha256: e5d5150a415b1252b2017d7d0aa13fe7ba9e09901480bea35e6d14c90a23cf3d -->
