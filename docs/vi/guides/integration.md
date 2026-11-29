# Tích hợp ứng dụng

| Bên dùng | Phạm vi tích hợp |
| --- | --- |
| Project Manager | Dùng crate này cho manifest và sổ đăng ký trao đổi, tập đọc đã xác thực, giao dịch, codec và gói. Project Manager sở hữu ngữ nghĩa vòng đời và cây logic. |
| Interface và Studio | Dựng Project Explorer từ ID, loại, tiêu đề và liên kết trong sổ đăng ký. Chỉ tải tài liệu khi có yêu cầu. Hỏi bên sở hữu chuyên ngành về khả năng chỉnh sửa schema hỗ trợ. |
| Remote | Cấp quyền lưu trữ và truyền dữ liệu trước khi xử lý định dạng. Cung cấp vùng tạm riêng có hạn mức để chuẩn bị bản nhập. Lease máy chủ, điều khiển Lab và phê duyệt thao tác vật lý vẫn thuộc các bên sở hữu tương ứng. |
| CLI | Cung cấp riêng thao tác kiểm tra metadata, xác minh và công bố. Hiển thị kết quả kiểm tra metadata cùng trạng thái tài nguyên chưa xác minh. Yêu cầu chọn đích mới tường minh để công bố. |
| Desktop | Giới hạn quyền truy cập native theo đường dẫn dự án, gói và vùng tạm đã chọn. Hiển thị xung đột revision, chẩn đoán phục hồi và quyền cho bên gọi. |
| WASM | Bắt đầu với `--no-default-features` cho API byte hoặc đánh giá feature package cho đầu vào trong bộ nhớ hỗ trợ seek. Kiểm chứng đích đã chọn và triển khai lưu trữ trình duyệt ở bên tiêu thụ. Dùng giải mã không mất dữ liệu cho payload cần chính xác. |

Mở snapshot đang làm việc bằng `Project::open`. Dùng ID trong sổ đăng ký làm
khóa lựa chọn ổn định. Lấy tài liệu và revision tài nguyên cục bộ dùng
cho lần chỉnh sửa bằng `Project::read_set`. Gắn token vào `ChangeSet` rồi
dùng `Project::apply_with_outcome` cùng sổ đăng ký codec của bên sở hữu.
Đọc lại khi có xung đột và kiểm tra kết quả đã công bố trước khi thử lại
sau cảnh báo độ bền hoặc dọn dẹp. Hiển thị kiểm tra cấu trúc riêng với
khả năng chỉnh sửa. Xem [Giao dịch](../architecture/transactions.md).

Với `.cirpkg`, `package::inspect` đọc metadata và `package::verify_only` xác
minh kho lưu trữ `Read + Seek` mà không truy cập đích. Dùng
`package::export_from` với `PackageSource` và đích `Write + Seek` để xuất
qua các nền tảng. `package::verify` native chuẩn bị bản nhập trong vùng tạm.
Công bố kết quả đã xác minh vào thư mục mới do bên gọi kiểm soát bằng
`publish_retryable`. Xem [Bảo mật gói](../architecture/package-security.md).

[Ứng dụng Rust độc lập](../../../examples/qualified_consumer.rs) chạy thử
các API này với schema chuyên ngành dành riêng cho kiểm thử. Ví dụ kiểm
chứng quy trình thư viện cục bộ. Tích hợp sản phẩm, lưu trữ trình duyệt và
cấp quyền thực thi cần bằng chứng riêng.

Contracts sở hữu các profile CircuitGraph dùng chung. Chuyển byte gốc cho
trình xác thực của bên sở hữu và tuân theo quy tắc chỉnh sửa của họ.
[Project Manager](https://github.com/cirnetlab/cirnet-project-manager) sở hữu
revision vòng đời EngineeringProject và tham chiếu artifact.
Revision SHA-256 của Core mô tả nội dung tệp cục bộ. Revision máy chủ và
cấp quyền Lab-First thuộc bên sở hữu dịch vụ hiện hành là Remote.
Hardware duy trì bảo vệ tại trạm.
Xem [bảng phân quyền sở hữu](https://github.com/cirnetlab/cirnet-rules/blob/master/en/references/architecture-routing.md).

Đối với ứng dụng có phiên, bao bọc token đọc Format trong phiên dự án đang
mở và gắn bao này với handle đã tạo nó. Digest có thể giống nhau giữa các
bản làm việc. Với phụ thuộc nội dung không cần payload tài liệu, dùng API
chỉ lấy revision với hash chính xác. Kiểm tra kết quả công bố và từ chối
có kiểu trước khi thử lại hoặc làm mới giao diện.

## Tài liệu kỹ thuật có kiểu

Chọn schema chính xác trong [Schema chuyên ngành kỹ thuật](../../../spec/engineering/README.md).
`EngineeringDocument::decode` và `encode` giữ các giá trị phần mở rộng có
namespace và kiểm tra quy tắc kỹ thuật nội bộ của tài liệu.
`CodecRegistry::new` cung cấp codec tích hợp cho đúng các khóa đó.
Sổ đăng ký vẫn nhận codec của bên sở hữu cho các khóa khác.

Dùng `Project::validate_engineering` để kiểm tra các tài liệu được hỗ trợ và
khóa tham chiếu chính xác trong dự án làm việc. Với ứng dụng portable,
quan sát tài liệu thuộc cùng một snapshot qua `EngineeringIndex` rồi cung
cấp digest của các tài nguyên tương ứng. Phụ thuộc thư viện và tham chiếu
mô hình được phân giải qua tài nguyên cục bộ đã đăng ký và liên kết đã
khai báo trong manifest. Dùng `ChangeSet` qua vùng staging để cập nhật
đồng thời phụ thuộc đã khóa và các tài liệu sử dụng nó.

Dự án làm việc tái sử dụng dữ liệu nội bộ đã xác thực khi ID tài liệu, khóa
schema và digest SHA-256 trùng khớp trong cùng giới hạn của dự án. Mỗi lượt
đọc byte hiện tại và phân giải quan hệ cùng revision phụ thuộc theo ứng viên
hiện tại. Dùng `Project::validate_engineering_full` để dựng lại toàn bộ dữ
liệu xác thực. Ứng dụng có thể đọc các biến thể thư viện, sơ đồ và lắp ráp
1.1 có kiểu và dùng các đối tượng 1.0 lồng bên trong để chiếu dạng cũ.
Nhóm tiếp điểm và liên kết trong assembly mô tả quan hệ vật lý do người dùng
thiết kế. Dẫn xuất topology từ các quan hệ đó độc lập với net sơ đồ mạch.

Ví dụ sau lấy mục đã đăng ký và byte đầu vào chính xác, rồi giữ phần mở rộng
của envelope khi chỉnh sửa và ghi lại sơ đồ:

```rust
use cirnet_format_project::{DocumentEntry, Limits, Result, engineering::EngineeringDocument};

fn normalize_schematic(entry: &DocumentEntry, bytes: &[u8], limits: &Limits) -> Result<Vec<u8>> {
    let (document, extensions) = EngineeringDocument::decode(entry, bytes, limits)?;
    if let EngineeringDocument::AuthoredSchematic(ref authored) = document {
        let _connectivity = authored.schematic.netlist()?;
    }
    document.encode(entry, extensions, limits)
}
```

Kiểm tra metadata gói đọc manifest. Xác minh nhập đầy đủ kiểm tra tính
toàn vẹn thành phần và các khóa tham chiếu kỹ thuật được hỗ trợ trước
khi công bố. Giữ byte gốc khi chuyển tiếp tài liệu chưa được hỗ trợ.

<!-- source: docs/en/guides/integration.md -->
<!-- source-sha256: 18274f21c6ef076e9fa85a8ae0f60b2e31b3d878c8f3587b7ca8e8a7e6378665 -->
