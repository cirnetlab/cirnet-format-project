# Container CAD và ranh giới adapter SolidCraft

[English](../../en/architecture/cad-container-v1.0.md) · [Tài liệu](../index.md)

Tài liệu `.circad` lưu thiết kế CAD có thẩm quyền và các payload ở định dạng
nguyên bản. Lắp ráp `.cir3d` sở hữu bố trí, phép biến đổi các thể hiện, cấu
trúc phân cấp, ràng buộc bố trí và tham chiếu đến mô hình đã đăng ký. Thành
phần và khớp lắp ráp nội bộ CAD thuộc thiết kế CAD. Gói `.cirpkg` chuyển
tài liệu và tài nguyên đã đăng ký cùng nhau.
[Định dạng dự án 1.1](../../../spec/1.1/README.md) quy định cách lưu trữ và
quản lý phiên bản.

## Sử dụng ranh giới container

Bật feature Cargo `package` để dùng API container CAD. Dùng `cad::inspect`
hoặc `CadReader::open` trên nguồn hỗ trợ seek để xem metadata của kho lưu
trữ và thiết kế. Xác minh nội dung bắt buộc theo luồng
trước khi tiếp nhận hoặc chuyển thiết kế CAD có phiên bản đã nhận diện.
Dùng `CadReader` để đọc nguyên byte JSON của bên sở hữu, sao chép blob bắt
buộc hoặc đối chiếu cache tùy chọn với định danh do bên sở hữu cung cấp. Bộ ghi nhận byte tài
liệu của bên sở hữu và blob nguyên bản. Trong một container, các payload
giống nhau cùng mã hóa chỉ được lưu một lần. Giữ nguồn ổn định trong lúc
kiểm tra hoặc sao chép.

Chọn Manifest 1.1 tường minh để đăng ký tài liệu `.circad`. Dùng
`DocumentEntry::declare_cad_container` để khai báo biểu diễn. Format Core
tái sử dụng đồ thị tài nguyên, revision theo byte, công bố theo vùng chuẩn
bị, phục hồi và xác minh gói. Chuyển nguyên byte khi bên sở hữu chưa thể
ghi lại an toàn. Giữ tài nguyên `.circad` cũ để trao đổi như bình thường
hoặc chủ động chuyển tài nguyên tương thích thành tài liệu, giữ nguyên ID,
đường dẫn và byte.

Đăng ký `CadCodecKey` chính xác bằng `CodecRegistry::register_cad` để bên
sở hữu xác thực và ghi nội dung. Khóa bao gồm phiên bản container, định
dạng và phiên bản schema chuyên ngành. Container đã qua xác minh cấu
trúc vẫn cần bên sở hữu xác thực feature, tham chiếu và mã hóa nguyên
bản. Đăng ký tường minh cặp nguồn và đích chuyển đổi bằng
`CodecRegistry::register_cad_migration`. Kết quả kiểm chứng của bên sở hữu
xác định nội dung nào có thể chỉnh sửa hoặc chuyển đổi mà không mất dữ liệu.

## Ánh xạ biểu diễn SolidCraft trong bên sở hữu tương lai

Các ánh xạ dưới đây xác định yêu cầu cho adapter `cirnet-cad` trong tương lai.
Nền tảng lưu trữ bảo toàn payload và tham chiếu. Các chức năng tạo mô hình,
giải ràng buộc, đánh giá hình học và chuyển đổi thuộc phạm vi tương lai.

| Đầu vào SolidCraft | Yêu cầu đối với adapter tương lai |
| --- | --- |
| Thiết kế ZIP `.sc`, `.solidcraft` cũ hoặc JSON thuần | Nhận diện theo byte và thẻ định dạng tường minh. Nhận diện header `solidcraft-container/1` của upstream và các thẻ cũ được hỗ trợ. Giữ nguồn gốc khi chưa chắc chuyển đổi hoặc trao đổi hai chiều sẽ bảo toàn dữ liệu. Tạo header và bảng kiểm kê CIRNET cho các payload đã xác minh. |
| JSON tài liệu `solidcraft/N`, `solvecraft/N` cũ và v1 không có thẻ | Ghi họ vào `schema.format` và phiên bản vào `schema.version`. Ví dụ, ánh xạ `solidcraft/N` thành họ `solidcraft` và chuỗi phiên bản số `N`, giữ `format_pending` trong byte tài liệu. Giữ nguyên byte JSON khi không cần điều chỉnh, gồm trường chưa hiểu và độ chính xác số. Kiểm chứng phép chuyển đổi của bên sở hữu với các phiên bản và thay đổi đang chờ đã nhận diện. |
| Thiết kế tham số | Giữ sketch, ràng buộc hình học, kích thước, tham số, biểu thức, cấu hình, thành phần, khớp, vật liệu và ngoại quan, kể cả gán theo mặt. Giữ thứ tự feature, trạng thái timeline, phụ thuộc, ID ổn định và tên hình học bền vững. Kiểm thử tham chiếu qua phép chuyển đổi tường minh. |
| `step_blob`, `mesh_blob`, `image_blob` và các tham chiếu nguồn khác của bên sở hữu | Đối chiếu toàn bộ tham chiếu nguồn có thẩm quyền với bảng kiểm kê container. Giữ nguyên byte STEP, mesh, bản ghi import và ảnh cùng cách mã hóa. Có thể giữ đường dẫn upstream `blobs/<sha256>.<encoding>` khi bên sở hữu xác nhận mã hóa. Khi phải đổi đường dẫn, kiểm chứng ánh xạ tham chiếu chính xác và thuận nghịch. |
| Mã hóa body nguyên bản | Giữ nguyên dữ liệu B-rep native của upstream. Envelope body đã rà soát có chữ ký `SCBREP05` và chứa schema hình học 4. Phiên bản envelope body và schema hình học độc lập với phiên bản tài liệu và container CAD. Chỉ đưa body native vào nội dung bắt buộc khi tài liệu của bên sở hữu xác định đó là dữ liệu có thẩm quyền. |
| `cache/preview.*` và `cache/model.json` cùng `cache/bodies.bin` | Bảo toàn hoặc tái tạo payload dẫn xuất tương thích qua bên sở hữu. Gắn cache với digest thiết kế có thẩm quyền, blob bắt buộc và các đầu vào đánh giá, nhà tạo, kernel, mã hóa được hỗ trợ. Cần ánh xạ tường minh giữa metadata cache của upstream và CIRNET. Tính lại khi chưa xác định được tính tương thích hoặc hợp lệ. |
| Trao đổi STEP và GLB | Giữ nguyên nguồn STEP khi đó là đầu vào thiết kế. Bên sở hữu sẽ xác định luồng nhập xuất STEP cho B-rep và lắp ráp, cùng trao đổi GLB để hiển thị, có đơn vị, trục, thể hiện, ngoại quan và báo cáo mất dữ liệu. Bảo toàn thiết kế tham số có thẩm quyền độc lập với dữ liệu trao đổi. |

Adapter xuất trong tương lai chỉ tái tạo container upstream khi bên sở hữu
đã xác minh định dạng nguồn, phiên bản, feature, tham chiếu và mã hóa nhị
phân. Kiểm chứng cần fixture có quyền sử dụng để so sánh trường, tham chiếu,
độ chính xác, byte nhị phân và kết quả trao đổi hai chiều. Tên thành viên
ZIP giống nhau xác lập quy ước lưu trữ. Khả năng nhập xuất upstream cần
kiểm chứng riêng.

## Kiểm chứng lưu trữ

Harness kiểm thử native tạo lại archive lưu trữ SolidCraft từ tài liệu
CIRNET và các phần đã lập chỉ mục, xác minh. Harness giữ nguyên byte của
tài liệu, header, tham chiếu blob, bản vẽ và dữ liệu plugin nếu có. Archive
gốc được giữ riêng để có thể khôi phục đúng byte. Header và sidecar chưa
biết, nội dung đã ký chưa xác minh nguồn gốc và tham chiếu bắt buộc chưa
giải quyết cần được bảo toàn dạng opaque. Format không cấp khả năng chuyên
ngành cho các tệp đó.

Revision upstream đã kiểm chứng giữ họ container và các định danh envelope
native hiện có. Revision này bổ sung kiểm thử cấu hình bật tắt khớp và thư
mục timeline, ghi trạng thái đầu mút Frame Member trong kết quả đánh giá mô
hình và đổi cách lưu có chữ ký và nguồn gốc. Giữ nguyên `format_pending`,
cấu hình đã tạo và byte nguồn gốc. Kiểm thử bỏ sidecar preview, model và
thumbnail đã nhận diện khỏi archive tạo lại và giữ chúng trong byte gốc.
Để dùng lại cache đã ánh xạ, bên sở hữu cần xác minh version upstream,
digest payload, producer, kernel, nguồn đánh giá và nền tảng tương ứng.

SolidCraft mặc định giới hạn tệp thiết kế ở 256 MiB, 10.000 phần và 768 MiB
sau giải nén, với giới hạn 512 MiB mỗi phần STEP, mesh và `.records`.
Đường CAD đã đăng ký của CIRNET mặc định giới hạn archive ở 512 MiB,
tài liệu CAD ở 32 MiB, ZIP ở 8.192 phần và tỷ lệ nén ở 2.048:1.
Hồ sơ áp dụng phải đáp ứng toàn bộ giới hạn. Cả hai đều giới hạn xử lý ZIP.
Nếu không thể ghi archive tương thích, hãy giữ nguồn dưới dạng tài nguyên
opaque khi hồ sơ hỗ trợ.

## Tài liệu upstream đã rà soát

Tham chiếu SolidCraft là commit
`e4b5b7f515939909d9eb6460c81b57c97b9451f6`. Hướng dẫn kiến trúc dựa trên cấu
trúc lưu thiết kế, mô hình chuyển đổi, blob định địa chỉ theo nội dung và
cache xem trước tách khỏi cache mô hình đã đánh giá. Workspace upstream
khai báo giấy phép MIT OR Apache-2.0 cho mã. Thương hiệu, hình biểu tượng
và nội dung bên thứ ba có điều khoản riêng. Rà soát quyền sử dụng và ghi
công với từng fixture hoặc đoạn mã tái sử dụng trong tương lai. Tài liệu này
dùng các nguồn upstream để tham khảo kiến trúc.

- [Container thiết kế](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/docs/design-container.md) · [B-rep nguyên bản](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/docs/native-brep.md)
- [Bộ đọc, bộ ghi và cơ chế phiên bản](https://github.com/tangency-labs/solidcraft/tree/e4b5b7f515939909d9eb6460c81b57c97b9451f6/crates/format) · [Phiên bản tài liệu](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/crates/doc/src/format.rs) · [Biểu diễn blob](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/crates/doc/src/blob.rs) · [I/O thiết kế và kiểm thử tương thích](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/crates/io/src/design.rs)
- [Thông báo của dự án](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/NOTICE) · [MIT](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/LICENSE-MIT) · [Apache-2.0](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/LICENSE-APACHE) · [Giấy phép thương hiệu](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/LICENSE-BRAND) · [Ghi công](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/ATTRIBUTION.md) · [Giấy phép bên thứ ba](https://github.com/tangency-labs/solidcraft/blob/e4b5b7f515939909d9eb6460c81b57c97b9451f6/THIRD-PARTY-LICENSES.txt)

<!-- source: docs/en/architecture/cad-container-v1.0.md -->
<!-- source-sha256: 7fad31bbfcbd723f77fe26259397018d4d3d7ce4c0167621561e49235e550953 -->
